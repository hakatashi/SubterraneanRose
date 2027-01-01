import type { Env } from "./env.ts";

/** Conditions of a goal (design.md, section 4.1). Those of single games will follow together with the games. */
const CONDITIONS: ReadonlySet<unknown> = new Set(["clear", "no_bomb", "no_miss"]);
/** Every category has this goal. */
const CLEAR = "clear";

/** Returns the goal as the database has it, or null if these are not the conditions of a goal. */
export function parseGoal(conditions: unknown): string | null {
  if (!Array.isArray(conditions) || !conditions.every((c) => CONDITIONS.has(c))) {
    return null;
  }
  // All of the goals so far include clearing the game.
  return conditions.includes(CLEAR) ? [...new Set<string>(conditions)].sort().join("+") : null;
}

export interface Challenge {
  /** The conditions. */
  goal: string[];
  /** Whether the pages show this one. True for exactly one challenge of a category. */
  selected: boolean;
}
export interface Category {
  id: string;
  /** How many runs there are of each kind. null if the kind is not known. */
  runs: { kind: string | null; count: number }[];
  /** When the latest run began. null if it is not known. */
  lastStartedAt: string | null;
  challenges: Challenge[];
}

interface ChallengeRow {
  category: string;
  goal: string;
  selected: number;
}

/** Of one category. */
function withClear(rows: ChallengeRow[]): Challenge[] {
  const added = rows.map(({ goal, selected }) => ({
    goal: goal.split("+"),
    selected: selected === 1,
  }));
  return [{ goal: [CLEAR], selected: !added.some((c) => c.selected) }, ...added];
}

/** The categories that this user has played, with the latest one first. */
export async function listCategories(env: Env, userId: string): Promise<Category[]> {
  const { results: kinds } = await env.DB.prepare(
    `select "category", "kind", count(*) as "count", max(ifnull("startedAt", '')) as "last" from "run"
     where "userId" = ? and "category" is not null group by "category", "kind" order by "category", "kind"`,
  )
    .bind(userId)
    .all<{ category: string; kind: string | null; count: number; last: string }>();
  const { results: challenges } = await env.DB.prepare(
    `select "category", "goal", "selected" from "challenge" where "userId" = ? order by "createdAt", "goal"`,
  )
    .bind(userId)
    .all<ChallengeRow>();
  return [...Map.groupBy(kinds, (k) => k.category)]
    .map(([id, rows]) => ({
      id,
      runs: rows.map(({ kind, count }) => ({ kind, count })),
      lastStartedAt:
        rows
          .map((r) => r.last)
          .sort()
          .at(-1) || null,
      challenges: withClear(challenges.filter((c) => c.category === id)),
    }))
    .sort((a, b) => (b.lastStartedAt ?? "").localeCompare(a.lastStartedAt ?? ""));
}

async function listChallenges(env: Env, userId: string, category: string): Promise<Challenge[]> {
  const { results } = await env.DB.prepare(
    `select "category", "goal", "selected" from "challenge" where "userId" = ? and "category" = ? order by "createdAt", "goal"`,
  )
    .bind(userId, category)
    .all<ChallengeRow>();
  return withClear(results);
}

async function hasPlayed(env: Env, userId: string, category: string): Promise<boolean> {
  const run = await env.DB.prepare(
    `select 1 from "run" where "userId" = ? and "category" = ? limit 1`,
  )
    .bind(userId, category)
    .first();
  return run !== null;
}

/** Returns all challenges of the category, or null if this user has not played it. Adding one again changes nothing. */
export async function addChallenge(
  env: Env,
  userId: string,
  category: string,
  goal: string,
): Promise<Challenge[] | null> {
  if (!(await hasPlayed(env, userId, category))) {
    return null;
  }
  if (goal !== CLEAR) {
    await env.DB.prepare(
      `insert into "challenge" ("userId", "category", "goal", "createdAt") values (?, ?, ?, ?) on conflict do nothing`,
    )
      .bind(userId, category, goal, new Date().toISOString())
      .run();
  }
  return listChallenges(env, userId, category);
}

/** Returns all challenges of the category, or null if this user does not have the given one. */
export async function selectChallenge(
  env: Env,
  userId: string,
  category: string,
  goal: string,
): Promise<Challenge[] | null> {
  if (!(await hasPlayed(env, userId, category))) {
    return null;
  }
  // A single statement, so that there is never more than one selected challenge.
  const { meta } = await env.DB.prepare(
    `update "challenge" set "selected" = ("goal" = ?1) where "userId" = ?2 and "category" = ?3
     and (?1 = '${CLEAR}' or exists (select 1 from "challenge" where "userId" = ?2 and "category" = ?3 and "goal" = ?1))`,
  )
    .bind(goal, userId, category)
    .run();
  return meta.changes || goal === CLEAR ? listChallenges(env, userId, category) : null;
}
