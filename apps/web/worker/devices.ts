import type { BetterAuthPlugin } from "better-auth";
import { createAuthEndpoint } from "better-auth/api";
import { redeemDeviceCode } from "better-auth/plugins/device-authorization";
import type { Env } from "./env.ts";

/** Better Auth requires an ID of the application. There is only one, so the server fills it in. */
export const CLIENT_ID = "throse";
export const MAX_NAME_LENGTH = 50;
const TOKEN = /^Bearer (throse_[\w-]{43})$/;
const DAY = 24 * 60 * 60 * 1000;

const hash = async (token: string) =>
  Buffer.from(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(token))).toString(
    "hex",
  );

/**
 * Exchanges an approved device code for a token that can only send records. Better Auth's own exchange returns a
 * session, which can do everything. Expiry, the polling interval and the single use are up to redeemDeviceCode.
 */
export const devicePairing = () =>
  ({
    id: "device-pairing",
    schema: {
      // Added to the table of the deviceAuthorization plugin. The user enters it when approving.
      deviceCode: { fields: { name: { type: "string", required: false } } },
      device: {
        fields: {
          userId: {
            type: "string",
            required: true,
            references: { model: "user", field: "id", onDelete: "cascade" },
            index: true,
          },
          name: { type: "string", required: true },
          tokenHash: { type: "string", required: true, unique: true, returned: false },
          createdAt: { type: "date", required: true },
          lastUsedAt: { type: "date", required: false },
        },
      },
    },
    endpoints: {
      redeemForDeviceToken: createAuthEndpoint.serverOnly(
        { method: "POST", metadata: { $Infer: { body: {} as { deviceCode: string } } } },
        async (ctx) => {
          const { deviceCode } = ctx.body;
          const { user, claimedDeviceCode } = await redeemDeviceCode({
            ctx,
            deviceCode,
            authorizeRedemption: async () => ({
              ownershipWhere: { field: "clientId", value: CLIENT_ID },
              context: undefined,
            }),
            prepareRedemption: () => undefined,
          });
          const token = `throse_${Buffer.from(crypto.getRandomValues(new Uint8Array(32))).toString("base64url")}`;
          await ctx.context.adapter.create({
            model: "device",
            data: {
              userId: user.id,
              name: (claimedDeviceCode as { name?: string | null }).name ?? "PC",
              tokenHash: await hash(token),
              createdAt: new Date(),
            },
          });
          return { token };
        },
      ),
    },
  }) satisfies BetterAuthPlugin;

/** Codes that nobody redeemed would stay forever. Recent ones stay, so that the PC learns that its code expired. */
export async function deleteOldCodes(env: Env): Promise<void> {
  await env.DB.prepare(`delete from "deviceCode" where "expiresAt" < ?`)
    .bind(new Date(Date.now() - DAY).toISOString())
    .run();
}

/** Returns false unless this user has opened the approval page of the code, and has not answered yet. */
export async function nameRequest(
  env: Env,
  userId: string,
  userCode: string,
  name: string,
): Promise<boolean> {
  const { meta } = await env.DB.prepare(
    `update "deviceCode" set "name" = ? where "userCode" = ? and "userId" = ? and "status" = 'pending'`,
  )
    .bind(name, userCode, userId)
    .run();
  return meta.changes > 0;
}

/** Finds the user that the token of a PC belongs to. */
export async function authenticateDevice(
  env: Env,
  authorization: string | undefined,
): Promise<{ userId: string; email: string } | null> {
  const token = authorization?.match(TOKEN)?.[1];
  if (!token) {
    return null;
  }
  const row = await env.DB.prepare(
    `select "device"."id", "device"."lastUsedAt", "user"."id" as "userId", "user"."email" from "device"
     join "user" on "user"."id" = "device"."userId" where "device"."tokenHash" = ?`,
  )
    .bind(await hash(token))
    .first<{ id: string; lastUsedAt: string | null; userId: string; email: string }>();
  if (!row) {
    return null;
  }
  // Once a day is enough to recognize a PC that is not used anymore.
  if (!row.lastUsedAt || Date.now() - Date.parse(row.lastUsedAt) > DAY) {
    await env.DB.prepare(`update "device" set "lastUsedAt" = ? where "id" = ?`)
      .bind(new Date().toISOString(), row.id)
      .run();
  }
  return { userId: row.userId, email: row.email };
}

export async function listDevices(env: Env, userId: string) {
  const { results } = await env.DB.prepare(
    `select "id", "name", "createdAt", "lastUsedAt" from "device" where "userId" = ? order by "createdAt" desc`,
  )
    .bind(userId)
    .all<{ id: string; name: string; createdAt: string; lastUsedAt: string | null }>();
  return results;
}

/** Only revokes devices of this user. The token stops working at once. */
export async function revokeDevice(env: Env, userId: string, id: string): Promise<boolean> {
  const { meta } = await env.DB.prepare(`delete from "device" where "id" = ? and "userId" = ?`)
    .bind(id, userId)
    .run();
  return meta.changes > 0;
}
