import { expect, test } from "vitest";
import app from "../worker/index.ts";

test("health check", async () => {
  const res = await app.request("/api/health");
  expect(res.status).toBe(200);
  expect(await res.json()).toEqual({ ok: true });
});

test("unknown paths return an error code", async () => {
  const res = await app.request("/api/unknown");
  expect(res.status).toBe(404);
  expect(await res.json()).toEqual({ error: "not_found" });
});
