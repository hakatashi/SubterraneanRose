import th11 from "../../../packages/sections/th11.json";
import en from "../../../packages/sections/locales/en.json";
import ja from "../../../packages/sections/locales/ja.json";
import zhHans from "../../../packages/sections/locales/zh-Hans.json";
import type { Locale } from "./i18n.ts";

const NAMES: Record<Locale, Record<string, string>> = { ja, en, "zh-Hans": zhHans };
const KINDS = new Map(
  [th11].flatMap(({ stages }) =>
    stages.flatMap(({ sections }) => sections.map(({ id, kind }) => [id, kind] as const)),
  ),
);
/** In the order of the numbers in the logs. */
const DIFFICULTIES = "ENHLX";

/** chapter, midboss, boss, intro or clear. Undefined for a section that is not in the tables. */
export const sectionKind = (id: string) => KINDS.get(id);

/**
 * The name does not say whether it is an attack of the midboss or of the boss.
 * Show that next to it, using sectionKind.
 */
export function sectionName(id: string, difficulty: number | null | undefined, locale: Locale) {
  const names = NAMES[locale];
  const name = names[id] ?? names[`${id}.${DIFFICULTIES[difficulty ?? -1]}`];
  if (name) {
    return name;
  }
  // The name depends on the difficulty, which is not known. Do not guess one.
  const all = Object.keys(names).filter((key) => key.startsWith(`${id}.`));
  return [...new Set(all.map((key) => names[key]))].join(" / ") || id;
}
