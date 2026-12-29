import { betterAuth, type BetterAuthOptions } from "better-auth";
import type { Env } from "./env.ts";

/** The provider tokens are only needed during the login, so they never reach the database. */
const NO_TOKENS = {
  accessToken: null,
  refreshToken: null,
  idToken: null,
  accessTokenExpiresAt: null,
  refreshTokenExpiresAt: null,
};

/** An empty list allows nobody. */
export function isAllowed(list: string | undefined, email: string | null | undefined): boolean {
  if (!email) return false;
  const allowed = (list ?? "").split(",").map((e) => e.trim().toLowerCase()).filter(Boolean);
  return allowed.includes(email.toLowerCase());
}

export function authOptions(env: Env) {
  return {
    database: env.DB,
    baseURL: env.BETTER_AUTH_URL,
    secret: env.BETTER_AUTH_SECRET,
    telemetry: { enabled: false },
    socialProviders: {
      google: { clientId: env.GOOGLE_CLIENT_ID, clientSecret: env.GOOGLE_CLIENT_SECRET, prompt: "select_account" },
      discord: { clientId: env.DISCORD_CLIENT_ID, clientSecret: env.DISCORD_CLIENT_SECRET },
    },
    user: {
      // Runs whenever a provider is used to log in, with what the provider says now. It does not run for
      // existing sessions, so the APIs have to check the list too.
      validateUserInfo: ({ user }) => {
        if (user.emailVerified !== true) return { error: "email_not_verified" };
        if (!isAllowed(env.ALLOWED_EMAILS, user.email)) return { error: "not_allowed" };
      },
    },
    databaseHooks: {
      account: {
        create: { before: async (account) => ({ data: { ...account, ...NO_TOKENS } }) },
        update: { before: async (account) => ({ data: { ...account, ...NO_TOKENS } }) },
      },
    },
    onAPIError: { errorURL: `${env.BETTER_AUTH_URL}/login` },
    advanced: { ipAddress: { ipAddressHeaders: ["cf-connecting-ip"] } },
  } satisfies BetterAuthOptions;
}

const create = (env: Env) => betterAuth(authOptions(env));
const instances = new WeakMap<Env, ReturnType<typeof create>>();

export function getAuth(env: Env) {
  let auth = instances.get(env);
  if (!auth) instances.set(env, (auth = create(env)));
  return auth;
}
