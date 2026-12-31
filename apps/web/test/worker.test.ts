import { expect, test } from "vitest";
import app from "../worker/app.ts";
import { migratedDatabase, testEnv } from "./support.ts";

const env = testEnv(migratedDatabase());
const get = (url: string) => app.request(url, {}, env);

test("health check", async () => {
  const res = await get("https://app.test/api/health");
  expect(res.status).toBe(200);
  expect(await res.json()).toEqual({ ok: true });
});

test("unknown API paths return an error code", async () => {
  const res = await get("https://app.test/api/unknown");
  expect(res.status).toBe(404);
  expect(await res.json()).toEqual({ error: "not_found" });
});

test.each([
  ["app.test", { "/": 200, "/runs/x": 200, "/api/health": 200, "/v1/health": 404, "/v1": 404 }],
  [
    "mod.test",
    {
      "/": 404,
      "/runs/x": 404,
      "/api/health": 404,
      "/api/auth/ok": 404,
      "/v1/health": 200,
      "/v1/unknown": 404,
    },
  ],
  ["localhost", { "/": 200, "/api/health": 200, "/v1/health": 200 }],
])("%s serves only its own paths", async (host, paths) => {
  for (const [path, status] of Object.entries(paths)) {
    expect([path, (await get(`https://${host}${path}`)).status]).toEqual([path, status]);
  }
});

test("the page of any run is the file that works for all addresses", async () => {
  const requested: string[] = [];
  const fetch = async (request: Request) => (requested.push(request.url), new Response("page"));
  const assets = { ...env, ASSETS: { fetch } as unknown as Fetcher };
  await app.request("https://app.test/runs/some-id", {}, assets);
  expect(requested).toEqual(["https://app.test/__spa-fallback"]);
});
