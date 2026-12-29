import { Hono } from "hono";
import { createMiddleware } from "hono/factory";
import { getAuth, isAllowed } from "./auth.ts";
import type { Env } from "./env.ts";

type AppEnv = { Bindings: Env; Variables: { userId: string } };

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
  if (hostname === c.env.MOD_HOST && !isModPath(pathname)) return c.notFound();
  if (hostname === c.env.APP_HOST && isModPath(pathname)) return c.notFound();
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
  const { headers, response: session } = await getAuth(c.env).api.getSession({ headers: c.req.raw.headers, returnHeaders: true });
  if (!session) return c.json({ error: "unauthorized" }, 401);
  // Removing someone from the list also has to stop the sessions they already have.
  if (!isAllowed(c.env.ALLOWED_EMAILS, session.user.email)) return c.json({ error: "not_allowed" }, 403);
  c.set("userId", session.user.id);
  await next();
  // Without this, an extended session never reaches the browser, and every request reads the database.
  for (const cookie of headers.getSetCookie()) c.header("set-cookie", cookie, { append: true });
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

// Pages. Unknown API paths must not reach the static files.
app.get("*", async (c, next) => {
  const { pathname } = new URL(c.req.url);
  if (isApiPath(pathname) || isModPath(pathname)) return next();
  return c.env.ASSETS.fetch(c.req.raw);
});

export default app;
