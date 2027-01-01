/** Must be the same as VERSION in packages/analysis. test/analysis.test.ts compares them. */
export const ANALYSIS_VERSION = 2;

/** What packages/analysis returns. The structs there explain the values. test/analysis.test.ts compares them. */
export type Analysis = { version: number } & (
  | { status: "ok"; summary: Summary; detail: Detail }
  | { status: "invalid" | "unsupported_version" }
);

export interface Counts {
  misses: number;
  bombs: number;
  /** If there are unknown misses, the real number can be higher than the known one. */
  lost_bombs: { known: number; unknown_misses: number };
}

export interface Summary extends Counts {
  skipped: number;
  gaps: number;
  kind: string | null;
  credits: number;
  end: string | null;
  frames: [number, number] | null;
  previous: string | null;
  game: string | null;
  difficulty: number | null;
  character: number | null;
  shot: number | null;
  category: string | null;
  started: string | null;
}

export interface Detail {
  sections_version: number | null;
  power: { unit: number; max: number } | null;
  stages: Stage[];
  misses: Miss[];
}

export interface Stage extends Counts {
  stage: number;
  frames: [number, number];
  complete: boolean;
  sections: Section[] | null;
  unassigned: Counts;
}

export interface Section extends Counts {
  id: string;
  /** null if it is not known. */
  passed: boolean | null;
  incomplete: boolean;
  visits: [number, number][];
  hidden: [number, number][];
}

export interface Miss {
  tick: number;
  stage: number;
  frame: number;
  section: string | null;
  power: number | null;
  lives: number | null;
  lost_bombs: number | null;
}

interface Exports {
  memory: WebAssembly.Memory;
  alloc(length: number): number;
  analyze(pointer: number, length: number): void;
  result_ptr(): number;
  result_len(): number;
}

/** Uses a new instance every time, because one that failed is left in an unknown state. */
export function analyze(module: WebAssembly.Module, log: Uint8Array): Analysis {
  const wasm = new WebAssembly.Instance(module).exports as unknown as Exports;
  const pointer = wasm.alloc(log.length);
  new Uint8Array(wasm.memory.buffer, pointer, log.length).set(log);
  wasm.analyze(pointer, log.length);
  const result = new Uint8Array(wasm.memory.buffer, wasm.result_ptr(), wasm.result_len());
  return JSON.parse(new TextDecoder().decode(result)) as Analysis;
}
