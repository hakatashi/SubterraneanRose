import { DurableObject } from "cloudflare:workers";
import type { Env } from "./env.ts";

/** One per user. Will hold the WebSockets of the pages that the user has open. */
export class Notifier extends DurableObject<Env> {
  async recordDiagnostics(id: string): Promise<void> {
    await this.ctx.storage.put("diagnostics", id);
  }

  async lastDiagnostics(): Promise<string | null> {
    return (await this.ctx.storage.get<string>("diagnostics")) ?? null;
  }
}
