import { getIP, isAPIError } from "better-auth/api";
import { type Context, Hono } from "hono";
import { createMiddleware } from "hono/factory";
import { getAuth, isAllowed } from "./auth.ts";
import { addChallenge, listCategories, parseGoal, selectChallenge } from "./categories.ts";
import {
  authenticateDevice,
  CLIENT_ID,
  deleteOldCodes,
  listDevices,
  MAX_NAME_LENGTH,
  nameRequest,
  revokeDevice,
} from "./devices.ts";
import type { Env } from "./env.ts";
import {
  findRun,
  listRuns,
  MAX_UPLOAD_BYTES,
  type Received,
  type ReceivedReplay,
  readReplay,
  readRun,
  receiveReplay,
  receiveRun,
  REPLAY_STATES,
  secondsUntilNextDay,
  type Upload,
} from "./runs.ts";

type AppEnv = { Bindings: Env; Variables: { userId: string } };
type UploadEnv = { Bindings: Env; Variables: { userId: string; upload: Upload } };

const app = new Hono<AppEnv>();

const isModPath = (path: string) => path === "/v1" || path.startsWith("/v1/");
const isApiPath = (path: string) => path === "/api" || path.startsWith("/api/");

// Errors are codes, not sentences. The side that displays them provides the text.
app.notFound((c) => c.json({ error: "not_found" }, 404));
app.onError((error, c) => {
  console.error(error);
  return c.json({ error: "internal_error" }, 500);
});

// The MOD and the browser use different domains. Local development has only one, which serves both.
app.use(async (c, next) => {
  const { hostname, pathname } = new URL(c.req.url);
  if (hostname === c.env.MOD_HOST && !isModPath(pathname)) {
    return c.notFound();
  }
  if (hostname === c.env.APP_HOST && isModPath(pathname)) {
    return c.notFound();
  }
  await next();
});

app.get("/v1/health", (c) => c.json({ ok: true }));
app.get("/api/health", (c) => c.json({ ok: true }));
app.on(["GET", "POST"], "/api/auth/*", (c) => getAuth(c.env).handler(c.req.raw));

const requireUser = createMiddleware<AppEnv>(async (c, next) => {
  // Other subdomains count as the same site, so SameSite cookies alone do not stop their requests.
  if (c.req.method !== "GET" && c.req.header("origin") !== new URL(c.env.BETTER_AUTH_URL).origin) {
    return c.json({ error: "bad_origin" }, 403);
  }
  const { headers, response: session } = await getAuth(c.env).api.getSession({
    headers: c.req.raw.headers,
    returnHeaders: true,
  });
  if (!session) {
    return c.json({ error: "unauthorized" }, 401);
  }
  // Removing someone from the list also has to stop the sessions they already have.
  if (!isAllowed(c.env.ALLOWED_EMAILS, session.user.email)) {
    return c.json({ error: "not_allowed" }, 403);
  }
  c.set("userId", session.user.id);
  await next();
  // Changing the headers would recreate the response, which loses the connection.
  if (c.res.status === 101) {
    return;
  }
  // Without this, an extended session never reaches the browser, and every request reads the database.
  for (const cookie of headers.getSetCookie()) {
    c.header("set-cookie", cookie, { append: true });
  }
});

// Sends an ID through R2, Queues and a Durable Object, to see that the environment works.
app.post("/api/diagnostics", requireUser, async (c) => {
  const userId = c.get("userId");
  const id = crypto.randomUUID();
  await c.env.BUCKET.put(`diagnostics/${userId}`, id);
  await c.env.QUEUE.send({ userId, id });
  return c.json({ id }, 202);
});
app.get("/api/diagnostics", requireUser, async (c) => {
  return c.json({ id: await c.env.NOTIFIER.getByName(c.get("userId")).lastDiagnostics() });
});

// Pairing of a PC. The sender shows the code, opens the URL and asks for the token until the user has answered.
const limitDevices = (name: "DEVICE_CODE_LIMITER" | "DEVICE_TOKEN_LIMITER") =>
  createMiddleware<AppEnv>(async (c, next) => {
    // Nobody is logged in here, so the address is all there is. For IPv6, this is the /64 network, because one
    // connection can use all of its addresses.
    const { success } = await c.env[name].limit({
      key: getIP(c.req.raw, getAuth(c.env).options) ?? "unknown",
    });
    if (!success) {
      return c.json({ error: "rate_limited" }, 429);
    }
    await next();
    c.header("cache-control", "no-store");
  });
/** The codes of RFC 8628, such as authorization_pending. */
const deviceError = (error: unknown): string => {
  const code =
    isAPIError(error) &&
    error.statusCode < 500 &&
    (error.body as { error?: unknown } | undefined)?.error;
  if (typeof code !== "string") {
    throw error;
  }
  return code;
};
app.post("/v1/device/code", limitDevices("DEVICE_CODE_LIMITER"), async (c) => {
  await deleteOldCodes(c.env);
  const code = await getAuth(c.env).api.deviceCode({ body: { client_id: CLIENT_ID } });
  return c.json({
    deviceCode: code.device_code,
    userCode: code.user_code,
    // The MOD must not contain URLs of pages, because their domain will change.
    verificationUrl: code.verification_uri_complete,
    expiresIn: code.expires_in,
    interval: code.interval,
  });
});
app.post("/v1/device/token", limitDevices("DEVICE_TOKEN_LIMITER"), async (c) => {
  const body = await c.req.json<{ deviceCode?: unknown } | null>().catch(() => null);
  if (typeof body?.deviceCode !== "string") {
    return c.json({ error: "invalid_request" }, 400);
  }
  try {
    return c.json(
      await getAuth(c.env).api.redeemForDeviceToken({ body: { deviceCode: body.deviceCode } }),
    );
  } catch (error) {
    return c.json({ error: deviceError(error) }, 400);
  }
});

app.get("/api/devices", requireUser, async (c) =>
  c.json({ devices: await listDevices(c.env, c.get("userId")) }),
);
app.post("/api/devices/approve", requireUser, async (c) => {
  const body = await c.req.json<{ userCode?: unknown; name?: unknown } | null>().catch(() => null);
  const name = typeof body?.name === "string" ? body.name.trim() : "";
  if (typeof body?.userCode !== "string") {
    return c.json({ error: "invalid_request" }, 400);
  }
  if (!name || name.length > MAX_NAME_LENGTH) {
    return c.json({ error: "bad_name" }, 400);
  }
  if (!(await nameRequest(c.env, c.get("userId"), body.userCode, name))) {
    return c.json({ error: "invalid_request" }, 400);
  }
  try {
    await getAuth(c.env).api.deviceApprove({
      body: { userCode: body.userCode },
      headers: c.req.raw.headers,
    });
  } catch (error) {
    return c.json({ error: deviceError(error) }, 400);
  }
  return c.json({ ok: true });
});
app.delete("/api/devices/:id", requireUser, async (c) =>
  (await revokeDevice(c.env, c.get("userId"), c.req.param("id")))
    ? c.json({ ok: true })
    : c.notFound(),
);

/** For the API of the MOD. A session does not work here, and the token does not work anywhere else. */
const requireDevice = createMiddleware<AppEnv>(async (c, next) => {
  const device = await authenticateDevice(c.env, c.req.header("authorization"));
  if (!device) {
    return c.json({ error: "unauthorized" }, 401);
  }
  if (!isAllowed(c.env.ALLOWED_EMAILS, device.email)) {
    return c.json({ error: "not_allowed" }, 403);
  }
  c.set("userId", device.userId);
  await next();
});

const CLIENT_RUN_ID = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
const SHA256 = /^[0-9a-f]{64}$/;
// Distributed MODs depend on these codes. Their meaning for the sender is in section 17.2 of design.md.
const REFUSALS = {
  bad_digest: 400,
  run_not_found: 404,
  different_log: 409,
  different_replay: 409,
  daily_limit: 429,
} as const;

/** Checks everything about an uploaded file that does not need the database. */
const acceptFile = createMiddleware<UploadEnv>(async (c, next) => {
  // Only approximate, unlike the daily limit.
  if (!(await c.env.RUN_LIMITER.limit({ key: c.get("userId") })).success) {
    return c.json({ error: "rate_limited" }, 429, { "retry-after": "60" });
  }
  if (!CLIENT_RUN_ID.test(c.req.param("clientRunId") ?? "")) {
    return c.json({ error: "bad_run_id" }, 400);
  }
  const sha256 = c.req.header("x-content-sha256");
  if (!sha256 || !SHA256.test(sha256)) {
    return c.json({ error: "digest_required" }, 400);
  }
  const bytes = Number(c.req.header("content-length"));
  if (!bytes || !c.req.raw.body) {
    return c.json({ error: "length_required" }, 411);
  }
  if (bytes > MAX_UPLOAD_BYTES) {
    return c.json({ error: "too_large" }, 413);
  }
  c.set("upload", { body: c.req.raw.body, bytes, sha256 });
  await next();
});
const answerUpload = (c: Context<UploadEnv>, result: Received | ReceivedReplay) => {
  if ("id" in result) {
    return c.json(result, 202);
  }
  if (result.error === "daily_limit") {
    c.header("retry-after", String(secondsUntilNextDay()));
  }
  return c.json(result, REFUSALS[result.error]);
};
app.put("/v1/runs/:clientRunId", requireDevice, acceptFile, async (c) => {
  const run = { userId: c.get("userId"), clientRunId: c.req.param("clientRunId") };
  return answerUpload(c, await receiveRun(c.env, run, c.get("upload")));
});
app.put("/v1/runs/:clientRunId/replay", requireDevice, acceptFile, async (c) => {
  const run = { userId: c.get("userId"), clientRunId: c.req.param("clientRunId") };
  const state = REPLAY_STATES.find((s) => s === c.req.header("x-replay-state"));
  if (!state) {
    return c.json({ error: "bad_replay_state" }, 400);
  }
  return answerUpload(c, await receiveReplay(c.env, run, state, c.get("upload")));
});
// Shows what the pipeline made of a log (docs/procedures/pipeline-on-staging.md).
app.get("/api/diagnostics/runs/:id", requireUser, async (c) => {
  const run = await findRun(c.env, c.get("userId"), c.req.param("id"));
  return run ? c.json(run) : c.notFound();
});

app.get("/api/runs", requireUser, async (c) =>
  c.json(await listRuns(c.env, c.get("userId"), { before: c.req.query("before") })),
);
app.get("/api/runs/:id", requireUser, async (c) => {
  const run = await readRun(c.env, c.get("userId"), c.req.param("id"));
  return run ? c.json(run) : c.notFound();
});
app.get("/api/runs/:id/replay", requireUser, async (c) => {
  const replay = await readReplay(c.env, c.get("userId"), c.req.param("id"));
  if (!replay) {
    return c.notFound();
  }
  return c.body(replay.body, 200, {
    "content-type": "application/octet-stream",
    "content-length": String(replay.bytes),
    "content-disposition": `attachment; filename="${replay.name}"`,
    "cache-control": "private, no-store",
    "x-content-type-options": "nosniff",
  });
});

app.get("/api/categories", requireUser, async (c) =>
  c.json({ categories: await listCategories(c.env, c.get("userId")) }),
);
app.get("/api/categories/:category/runs", requireUser, async (c) =>
  c.json(
    await listRuns(c.env, c.get("userId"), {
      category: c.req.param("category"),
      before: c.req.query("before"),
    }),
  ),
);
// Both expect the conditions of the goal, and answer with all challenges of the category.
const changeChallenges =
  (change: typeof addChallenge) => async (c: Context<AppEnv, "/api/categories/:category/*">) => {
    const body = await c.req.json<{ goal?: unknown } | null>().catch(() => null);
    const goal = parseGoal(body?.goal);
    if (goal === null) {
      return c.json({ error: "bad_goal" }, 400);
    }
    const challenges = await change(c.env, c.get("userId"), c.req.param("category"), goal);
    return challenges ? c.json({ challenges }) : c.notFound();
  };
app.post("/api/categories/:category/challenges", requireUser, changeChallenges(addChallenge));
app.put(
  "/api/categories/:category/selected-challenge",
  requireUser,
  changeChallenges(selectChallenge),
);

// The WebSocket on which the user's pages learn about new runs.
app.get(
  "/api/notifications",
  async (c, next) => {
    if (c.req.header("upgrade")?.toLowerCase() !== "websocket") {
      return c.json({ error: "upgrade_required" }, 426);
    }
    // Browsers let any site open a WebSocket, with the cookies of this one.
    if (c.req.header("origin") !== new URL(c.env.BETTER_AUTH_URL).origin) {
      return c.json({ error: "bad_origin" }, 403);
    }
    await next();
  },
  requireUser,
  (c) => c.env.NOTIFIER.getByName(c.get("userId")).fetch(c.req.raw),
);

// The build cannot know the IDs, so there is one file for all runs. The page itself asks the API.
app.get("/runs/:id", (c) =>
  c.env.ASSETS.fetch(new Request(new URL("/__spa-fallback", c.req.url), c.req.raw)),
);
// Pages. Unknown API paths must not reach the static files.
app.get("*", async (c, next) => {
  const { pathname } = new URL(c.req.url);
  if (isApiPath(pathname) || isModPath(pathname)) {
    return next();
  }
  return c.env.ASSETS.fetch(c.req.raw);
});

export default app;
