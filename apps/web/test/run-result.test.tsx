import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { beforeEach, expect, test } from "vitest";
import i18n from "../app/i18n.ts";
import { RunDetail, RunTable } from "../app/run-result.tsx";
import { analyze } from "../worker/analysis.ts";
import type { RunResult } from "../worker/runs.ts";

const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url));
const wasm = new WebAssembly.Module(
  read("target/wasm32-unknown-unknown/release/subrose_analysis.wasm"),
);
const base = {
  id: "x",
  status: "done",
  error: null,
  createdAt: "2027-01-01T00:00:00Z",
  replay: null,
} as const;

function analyzed(log: string): RunResult {
  const result = analyze(wasm, Buffer.from(log));
  if (result.status !== "ok") {
    throw new Error(result.status);
  }
  return { ...base, summary: result.summary, detail: result.detail };
}
const sample = (name: string) =>
  analyzed(read(`packages/event-format/samples/${name}`).toString("utf8"));

/** The text of every row of the tables, by its first cell. */
function rows(html: string): Record<string, string[]> {
  const all = [...html.matchAll(/<tr>(.*?)<\/tr>/g)].map(([, row]) =>
    [...row!.matchAll(/<t[hd][^>]*>(.*?)<\/t[hd]>/g)].map(([, cell]) =>
      cell!.replaceAll(/<[^>]*>/g, ""),
    ),
  );
  return Object.fromEntries(all.map(([first, ...rest]) => [first, rest]));
}
const detail = (run: RunResult) => renderToStaticMarkup(<RunDetail run={run} />);
const list = (run: RunResult) =>
  renderToStaticMarkup(
    <MemoryRouter>
      <RunTable runs={[run]} />
    </MemoryRouter>,
  );

beforeEach(() => i18n.changeLanguage("ja"));

test("zero, not passed and unknown look different", () => {
  const complete = detail(sample("gameover-continue.log"));
  expect(rows(complete)).toMatchObject({
    合計: ["2", "2", "1", ""],
    道中1: ["0", "1", "0", ""],
    "中ボス 通常1": ["2", "1", "1", ""],
    "ボス 通常1": ["通過せず", ""],
  });
  expect(complete).toContain("ゲームオーバー");
  expect(complete).not.toContain("欠け");

  const crashed = detail(sample("crashed.log"));
  expect(rows(crashed)["ボス 通常1"]).toEqual(["分からない", ""]);
  expect(crashed).toContain("異常終了");
  expect(crashed).toContain("この面には、記録の欠けた所か");
});

test("missing records and unknown values are shown", () => {
  const log = read("packages/event-format/samples/gameover-continue.log").toString("utf8");
  const header = log.slice(0, log.indexOf("\n") + 1);
  const run = analyzed(
    `${header}f\t1\t1\t1\necl\t0\t6bc4608d\necl\t1\t052a4afc\nmain\t0\t68240\t1.000\n` +
      "f\t60\t1\t60\ngap\t9\nmain\t0\t68393\t1.000\nmiss\tlives=2>1\tpower=20\nbomb\nend\ttitle\n",
  );
  const partly = "0 以上(求められないミスが 1 回)";
  expect(rows(detail(run))).toMatchObject({
    合計: [partly, "1", "1", ""],
    区間が分からないもの: [partly, "1", "1", ""],
    道中1: ["0", "0", "0", expect.stringContaining("欠けている")],
  });
  expect(list(run)).toContain("欠けている");
  expect(list(sample("damaged.log"))).toContain("欠けている");
});

test("runs without a result say why", () => {
  const empty = { ...base, summary: null, detail: null };
  const pending = { ...empty, status: "pending" } as const;
  expect(list(pending)).toContain("集計待ち");
  expect(detail(pending)).toContain("集計待ち");
  const failed = { ...empty, status: "failed", error: "unsupported_version" } as const;
  expect(list(failed)).toContain("集計できませんでした");
  expect(detail(failed)).toContain("まだ対応していません");
});

test("a result of version 0 does not look like 0 lost bombs", () => {
  const old = { ...base, summary: { misses: 3, bombs: 4, end: "clear" }, detail: null };
  expect(rows(detail(old))).toMatchObject({ 分からない: ["3", "4"] });
  expect(detail(old)).toContain("面と区間ごとの集計がありません");
});

test("a result of version 2 is shown without the values that it does not have", () => {
  const now = analyzed(read("packages/analysis/golden/hard-marisa-c.log").toString("utf8"));
  const without = <T extends object>(value: T, ...keys: string[]) =>
    Object.fromEntries(Object.entries(value).filter(([key]) => !keys.includes(key))) as T;
  const stages = now.detail!.stages.map((stage) => ({
    ...without(stage, "life_pieces", "lives_at_end", "lives", "power", "gaps"),
    sections: stage.sections!.map((s) =>
      without(s, "length", "spell", "life_piece", "power_start", "power_gained"),
    ),
  }));
  const old: RunResult = {
    ...now,
    summary: without(now.summary!, "life_pieces", "extends", "reached"),
    detail: { ...without(now.detail!, "bombs"), stages },
  };
  expect(detail(old)).toBe(detail(now));
  expect(list(old)).toBe(list(now));
});

test("a result of version 3 is shown without the values that it does not have", () => {
  const now = analyzed(read("packages/analysis/golden/hard-marisa-c.log").toString("utf8"));
  // It had the same numbers, but nothing about hits.
  const old: RunResult = JSON.parse(JSON.stringify(now), (key, value) =>
    ["hits", "nb", "nmnb", "inconsistencies", "deathbomb", "cheats"].includes(key)
      ? undefined
      : value,
  );
  expect(old.summary).not.toHaveProperty("hits");
  expect(detail(old)).toBe(detail(now));
  expect(list(old)).toBe(list(now));
});

test("the numbers of a real play are shown for every stage", () => {
  const html = detail(
    analyzed(read("packages/analysis/golden/hard-marisa-c.log").toString("utf8")),
  );
  expect(html.match(/<h2>.*?<\/h2>/g)).toEqual(
    [1, 2, 3, 4, 5, 6].map((stage) => `<h2>${stage}面</h2>`),
  );
  expect(html).not.toContain("分からない");
  expect(html).not.toContain("th11-");
  expect(rows(html)).toHaveProperty(["ボス 屍霊「食人怨霊」"]); // Hard
  expect(rows(html)).toHaveProperty(["ボス 想起「のびーるアーム」"]); // Marisa C
});

test("cheats are shown, also if it is unknown whether there were any", () => {
  const run = sample("thprac.log");
  for (const html of [detail(run), list(run)]) {
    expect(html).toContain("統計に入りません(無敵 自動喰らいボム)");
  }
  const other = (cheats: NonNullable<RunResult["summary"]>["cheats"]) => {
    const result = { ...run, summary: { ...run.summary, cheats } };
    return detail(result) + list(result);
  };
  expect(other({ state: "unknown" })).toContain("使ったか分かりません");
  for (const cheats of [{ state: "none" }, null, undefined] as const) {
    expect(other(cheats)).not.toContain("使った");
  }
});

test("the replay can be downloaded, and a partial one is marked", () => {
  const html = (replay: RunResult["replay"]) =>
    detail({ ...sample("gameover-continue.log"), replay });
  expect(html(null)).not.toContain("リプレイ");
  expect(html("complete")).toContain('href="/api/runs/x/replay"');
  expect(html("complete")).not.toContain("途中経過");
  expect(html("unknown")).not.toContain("途中経過");
  expect(html("partial")).toContain("途中経過");
});
