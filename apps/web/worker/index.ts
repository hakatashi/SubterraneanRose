import app from "./app.ts";
import type { DiagnosticsMessage, Env } from "./env.ts";

export { Notifier } from "./notifier.ts";

export default {
  fetch: app.fetch,
  async queue(batch, env) {
    for (const message of batch.messages) {
      const { userId } = message.body;
      const stored = await env.BUCKET.get(`diagnostics/${userId}`);
      if (!stored) throw new Error("The object written before sending the message is missing");
      await env.NOTIFIER.getByName(userId).recordDiagnostics(await stored.text());
    }
  },
} satisfies ExportedHandler<Env, DiagnosticsMessage>;
