import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { largeLog } from "../scripts/large-log.ts";
import { ANALYSIS_VERSION, type Analysis, analyze } from "../worker/analysis.ts";

const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url));
const wasm = new WebAssembly.Module(
  read("target/wasm32-unknown-unknown/release/subrose_analysis.wasm"),
);

/** The compiler checks this against the types, and the test checks it against the real result. */
const hits = { deathbombs: 0, shielded: 0, unknown: 0 };
const counts = {
  misses: 2,
  bombs: 1,
  lost_bombs: { known: 2, unknown_misses: 0 },
  hits: { ...hits, deathbombs: 1 },
};
const none = { misses: 0, bombs: 0, lost_bombs: { known: 0, unknown_misses: 0 }, hits };
const section = "th11-1-chapter-1";
const fight = "th11-1-midboss-1";
const place = {
  incomplete: false,
  hidden: [],
  length: null,
  spell: null,
  life_piece: null,
  power_start: null,
  power_gained: null,
};
const hit = { tick: 2760, stage: 1, frame: 2161, section: fight };
const bomb = { tick: 2764, stage: 1, frame: 2165, section: fight };
const expected: Analysis = {
  version: ANALYSIS_VERSION,
  status: "ok",
  summary: {
    ...counts,
    skipped: 0,
    gaps: 0,
    kind: "full",
    credits: 1,
    end: "gameover",
    life_pieces: { timeout: 0, uncollected: 0, unknown: 0 },
    extends: 0,
    reached: { stage: 1, section },
    nb: { state: "broken", at: bomb, maybe_earlier: false },
    nmnb: { state: "broken", at: hit, maybe_earlier: false },
    cheats: null,
    inconsistencies: 0,
    frames: [600, 5100],
    previous: null,
    game: "th11",
    difficulty: 1,
    character: 0,
    shot: 0,
    category: "th11.normal.reimu-a",
    started: "2027-01-01T12:00:00+09:00",
  },
  detail: {
    sections_version: 1,
    power: { unit: 20, max: 80 },
    stages: [
      {
        ...counts,
        stage: 1,
        frames: [600, 5100],
        complete: true,
        // The test leaves out the other ones that were not passed.
        sections: [
          {
            ...none,
            ...place,
            id: section,
            passed: true,
            visits: [
              [1, 2110],
              [2401, 4401],
            ],
            hidden: [[2111, 2400]],
            misses: 1,
            length: 4111,
            power_start: 40,
          },
          {
            ...counts,
            ...place,
            id: fight,
            passed: true,
            visits: [[2111, 2400]],
            misses: 1,
            length: 290,
            life_piece: "missed",
            power_start: 40,
            power_gained: 20,
          },
          { ...none, ...place, id: "th11-1-clear", passed: false, visits: [] },
        ],
        unassigned: none,
        life_pieces: { timeout: 0, uncollected: 0, unknown: 0 },
        lives_at_end: [-1, 0],
        lives: [
          [1, 1, 0],
          [2307, 0, 0],
          [4401, -1, 0],
        ],
        power: [
          [1, 40],
          [2120, 60],
          [2165, 40],
          [2410, null],
          [4401, 0],
        ],
        gaps: [],
      },
    ],
    misses: [
      { tick: 2906, stage: 1, frame: 2307, section: fight, power: 40, lives: 0, lost_bombs: 2 },
      { tick: 5000, stage: 1, frame: 4401, section, power: 0, lives: -1, lost_bombs: 0 },
    ],
    bombs: [{ ...bomb, power: 60, deathbomb: true }],
    hits: [{ ...hit, outcome: "deathbomb" }],
    inconsistencies: [],
  },
};

test("the types describe what the analysis returns", () => {
  const got = analyze(wasm, read("packages/event-format/samples/gameover-continue.log"));
  const stage = got.status === "ok" ? got.detail.stages[0] : undefined;
  if (stage?.sections) {
    stage.sections = stage.sections.filter((s) => s.passed || s.id === "th11-1-clear");
  }
  expect(got).toEqual(expected);
});

test("the log for measuring the pipeline looks like a real run", () => {
  const text = largeLog();
  const result = analyze(wasm, new TextEncoder().encode(text));
  expect(result).toMatchObject({
    status: "ok",
    summary: { misses: 6, hits, inconsistencies: 0, skipped: 0, gaps: 0 },
  });
  // About as large as the log of a real run.
  expect(text.length).toBeGreaterThan(900_000);
  expect(text.length).toBeLessThan(1_100_000);
});
