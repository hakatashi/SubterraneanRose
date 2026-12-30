import { DurableObject } from "cloudflare:workers";
import type { Env } from "./env.ts";

/** Only tells that something changed. The page fetches the content through the API. */
export interface Notice {
  type: "run";
  id: string;
}

/** One per user. Holds the WebSockets of the pages that the user has open. */
export class Notifier extends DurableObject<Env> {
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    // Answers without waking the object up.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  /** The caller has to check the user and the origin. */
  override fetch(): Response {
    const { 0: client, 1: server } = new WebSocketPair();
    // Unlike server.accept(), this lets the object hibernate while it waits.
    this.ctx.acceptWebSocket(server);
    return new Response(null, { status: 101, webSocket: client });
  }

  notifyRun(id: string): void {
    const notice = JSON.stringify({ type: "run", id } satisfies Notice);
    for (const socket of this.ctx.getWebSockets()) {
      try {
        socket.send(notice);
      } catch {
        // The connection is closing. The page fetches the list when it connects again.
      }
    }
  }

  async recordDiagnostics(id: string): Promise<void> {
    await this.ctx.storage.put("diagnostics", id);
  }

  async lastDiagnostics(): Promise<string | null> {
    return (await this.ctx.storage.get<string>("diagnostics")) ?? null;
  }
}
