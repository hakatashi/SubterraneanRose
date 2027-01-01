import { expect, test } from "vitest";
import { sectionKind, sectionName } from "../app/section-name.ts";

test("the name of a spell card depends on the difficulty", () => {
  const names = [0, 1, 2, 3].map((difficulty) => sectionName("th11-6-boss-4", difficulty, "ja"));
  expect(names).toEqual([
    "爆符「プチフレア」",
    "爆符「メガフレア」",
    "爆符「ギガフレア」",
    "爆符「ペタフレア」",
  ]);
  expect(sectionName("th11-ex-boss-18", 4, "ja")).toBe("「サブタレイニアンローズ」");
});

test("every language has its own names", () => {
  const names = (["ja", "en", "zh-Hans"] as const).map((locale) =>
    sectionName("th11-3-midboss-1", 1, locale),
  );
  expect(names).toEqual(["通常1", "Nonspell 1", "非符 1"]);
});

test("all names are shown if the difficulty is not known", () => {
  for (const difficulty of [null, undefined, 9]) {
    expect(sectionName("th11-1-boss-2", difficulty, "ja")).toBe(
      "罠符「キャプチャーウェブ」 / 蜘蛛「石窟の蜘蛛の巣」",
    );
    expect(sectionName("th11-1-chapter-1", difficulty, "ja")).toBe("道中1");
  }
});

test("a section that is not in the tables keeps its ID", () => {
  expect(sectionName("th11-1-boss-99", 1, "ja")).toBe("th11-1-boss-99");
  expect(sectionKind("th11-1-boss-99")).toBeUndefined();
  expect(sectionKind("th11-1-boss-1")).toBe("boss");
});
