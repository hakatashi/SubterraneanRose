import analysis from "../../../target/wasm32-unknown-unknown/release/subrose_analysis.wasm";
import app from "./app.ts";
import type { Env, Message } from "./env.ts";
import { processRun } from "./runs.ts";

export { Notifier } from "./notifier.ts";

export default {
  fetch: app.fetch,
  async queue(batch, env) {
    for (const { body, attempts } of batch.messages) {
      if ("runId" in body) {
        await processRun(env, analysis, body, attempts);
        continue;
      }
      const { userId } = body;
      const stored = await env.BUCKET.get(`diagnostics/${userId}`);
      if (!stored) {
        throw new Error("The object written before sending the message is missing");
      }
      await env.NOTIFIER.getByName(userId).recordDiagnostics(await stored.text());
    }
  },
} satisfies ExportedHandler<Env, Message>;
