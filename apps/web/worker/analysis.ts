/** Must be the same as VERSION in packages/analysis. test/analysis.test.ts compares them. */
export const ANALYSIS_VERSION = 3;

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

/** The life pieces that the player could have got without fewer misses. */
export interface LostPieces {
  timeout: number;
  uncollected: number;
  /** For these, it is not known whether they were lost. */
  unknown: number;
}

export interface Summary extends Counts {
  skipped: number;
  gaps: number;
  kind: string | null;
  credits: number;
  end: string | null;
  /** null if there is no section table for the stages. */
  life_pieces: LostPieces | null;
  extends: number;
  /** Where the run ended. */
  reached: { stage: number; section: string | null } | null;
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
  bombs: Bomb[];
}

export interface Stage extends Counts {
  stage: number;
  frames: [number, number];
  complete: boolean;
  sections: Section[] | null;
  unassigned: Counts;
  life_pieces: LostPieces | null;
  /** The lives and their pieces. null if they are not known. The lives are -1 if the game is over. */
  lives_at_end: [number, number] | null;
  /** Frame, lives, and pieces, whenever one of them changed. */
  lives: [number, number | null, number | null][];
  /** Frame and power, whenever it changed. */
  power: [number, number | null][];
  /** The last frame before each gap, and the first one after it. */
  gaps: [number, number][];
}

export interface Section extends Counts {
  id: string;
  /** null if it is not known. */
  passed: boolean | null;
  incomplete: boolean;
  visits: [number, number][];
  hidden: [number, number][];
  /** In frames. null if something is missing, as for the power. */
  length: number | null;
  /** captured is null if the run ended before the spell card did, or if it is not known. */
  spell: { number: number; captured: boolean | null } | null;
  /** null if it has no piece, or if the run ended before the attack did, without a miss. */
  life_piece:
    | "got"
    | "missed"
    | "timeout"
    | "previous_timeout"
    | "uncollected"
    | "full"
    | "unknown"
    | null;
  power_start: number | null;
  power_gained: number | null;
}

export interface Bomb {
  tick: number;
  stage: number;
  frame: number;
  section: string | null;
  /** Before the bomb. */
  power: number | null;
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

type Older<T, Added extends keyof T> = Omit<T, Added> & Partial<Pick<T, Added>>;
type OlderSection = Older<
  Section,
  "length" | "spell" | "life_piece" | "power_start" | "power_gained"
>;
/** As it may be stored: what version 3 added is missing until a run is analyzed again. Do not show it as 0 or as none. */
export type StoredStage = Omit<
  Older<Stage, "life_pieces" | "lives_at_end" | "lives" | "power" | "gaps">,
  "sections"
> & { sections: OlderSection[] | null };
export type StoredDetail = Omit<Older<Detail, "bombs">, "stages"> & { stages: StoredStage[] };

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
