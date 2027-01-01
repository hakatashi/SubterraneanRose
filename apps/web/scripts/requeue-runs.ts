// Finds runs whose analysis got stuck, failed or is outdated, and queues them again (docs/procedures/requeue-runs.md).
// Usage: node scripts/requeue-runs.ts [--failed] [--outdated] [--send]
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { experimental_readRawConfig } from "wrangler";
import { ANALYSIS_VERSION } from "../worker/analysis.ts";
import type { RunMessage } from "../worker/env.ts";
import { REQUEUE_AFTER } from "../worker/runs.ts";

/** Calls the API of Cloudflare, with a path below the account. With a body, this is a POST request. */
export type Api = (path: string, body?: object) => Promise<unknown>;
export interface Target {
  databaseId: string;
  queueName: string;
}
export interface FoundRun extends RunMessage {
  status: "pending" | "failed" | "done";
  updatedAt: string;
}

/** The limit of Queues. */
const MAX_BATCH = 100;

/**
 * Runs that are still pending after a while. With `failed`, also those that failed for a reason other than their log.
 * With `outdated`, also those whose result, or failure to read the log, is from an older version of the analysis.
 * Queues can be late, but queuing a run twice does no harm.
 */
export async function findRuns(
  api: Api,
  { databaseId }: Target,
  { failed = false, outdated = false, now = Date.now() } = {},
): Promise<FoundRun[]> {
  const [answer] = (await api(`/d1/database/${databaseId}/query`, {
    sql: `select "id" as "runId", "userId", "clientRunId", "status", "updatedAt" from "run"
      where ("status" = 'pending'${failed ? ` or ("status" = 'failed' and "error" = 'internal_error')` : ""}${outdated ? ` or "analysisVersion" < ?` : ""})
      and "updatedAt" < ? order by "updatedAt"`,
    params: [...(outdated ? [ANALYSIS_VERSION] : []), new Date(now - REQUEUE_AFTER).toISOString()],
  })) as { results: FoundRun[] }[];
  return answer!.results;
}

/** Does not touch the database, so a run keeps its status until the analysis has a new result. */
export async function requeue(api: Api, { queueName }: Target, runs: FoundRun[]): Promise<void> {
  const queues = (await api("/queues?per_page=100")) as { queue_id: string; queue_name: string }[];
  const queue = queues.find((q) => q.queue_name === queueName);
  if (!queue) {
    throw new Error(`There is no queue with the name ${queueName}`);
  }
  for (let i = 0; i < runs.length; i += MAX_BATCH) {
    const messages = runs.slice(i, i + MAX_BATCH).map(({ runId, userId, clientRunId }) => ({
      body: { runId, userId, clientRunId } satisfies RunMessage,
      content_type: "json",
    }));
    await api(`/queues/${queue.queue_id}/messages/batch`, { messages });
  }
}

/** With the login of wrangler, or with CLOUDFLARE_API_TOKEN. */
async function connect(): Promise<Api> {
  const wrangler = fileURLToPath(new URL("../node_modules/.bin/wrangler", import.meta.url));
  const { token } = JSON.parse(
    execFileSync(wrangler, ["auth", "token", "--json"], { encoding: "utf8" }),
  ) as { token?: string };
  if (!token) {
    throw new Error("wrangler has no token. Global API keys are not supported");
  }
  const call = async (path: string, body?: object): Promise<unknown> => {
    const res = await fetch(`https://api.cloudflare.com/client/v4${path}`, {
      method: body ? "POST" : "GET",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
      body: body && JSON.stringify(body),
    });
    const text = await res.text();
    const answer = res.ok
      ? (JSON.parse(text) as { success: boolean; result: unknown })
      : { success: false, result: null };
    if (!answer.success) {
      throw new Error(`Cloudflare answered with HTTP ${res.status}: ${text.slice(0, 500)}`);
    }
    return answer.result;
  };
  let account = process.env.CLOUDFLARE_ACCOUNT_ID;
  if (!account) {
    const accounts = (await call("/accounts")) as { id: string }[];
    if (accounts.length !== 1) {
      throw new Error(
        "Set CLOUDFLARE_ACCOUNT_ID, because the login does not have exactly 1 account",
      );
    }
    account = accounts[0]!.id;
  }
  return (path, body) => call(`/accounts/${account}${path}`, body);
}

if (import.meta.main) {
  const { values } = parseArgs({
    options: {
      failed: { type: "boolean" },
      outdated: { type: "boolean" },
      send: { type: "boolean" },
    },
  });
  const { rawConfig } = experimental_readRawConfig({
    config: fileURLToPath(new URL("../wrangler.jsonc", import.meta.url)),
  });
  const target = {
    databaseId: rawConfig.d1_databases!.find((d) => d.binding === "DB")!.database_id!,
    queueName: rawConfig.queues!.producers!.find((q) => q.binding === "QUEUE")!.queue!,
  };
  const api = await connect();
  const runs = await findRuns(api, target, values);
  console.log(`${rawConfig.name}: ${runs.length} runs, without those of the last 10 minutes`);
  for (const { runId, status, updatedAt } of runs) {
    console.log(`${runId}  ${status.padEnd(7)}  ${updatedAt}`);
  }
  if (runs.length && values.send) {
    await requeue(api, target, runs);
    console.log("Queued all of them again.");
  } else if (runs.length) {
    console.log("Nothing was changed. Add --send to queue them again.");
  }
}
