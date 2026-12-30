import { Hono } from "hono";

const app = new Hono();

// Errors are codes, not sentences. The side that displays them provides the text.
app.notFound((c) => c.json({ error: "not_found" }, 404));
app.get("/api/health", (c) => c.json({ ok: true }));

export default app;
