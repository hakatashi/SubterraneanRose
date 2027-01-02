/** Must be the same as VERSION in packages/analysis. test/analysis.test.ts compares them. */
export const ANALYSIS_VERSION = 5;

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
  /** Without the misses. null if it is not known how the game shows them. */
  hits: { deathbombs: number; shielded: number; unknown: number } | null;
}

export interface Moment {
  tick: number;
  stage: number;
  frame: number;
  section: string | null;
}

/** Until the end of the run, whatever that was. If it is unknown, something is missing in the log. */
export type Streak =
  | { state: "kept" | "unknown" }
  | { state: "broken"; at: Moment; maybe_earlier: boolean };

/** The life pieces that the player could have got without fewer misses. */
export interface LostPieces {
  timeout: number;
  uncollected: number;
  /** For these, it is not known whether they were lost. */
  unknown: number;
}

export type Cheat = "invincible" | "lives" | "power" | "time" | "bomb";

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
  /** Without a bomb, and without a bomb or a hit. null if this is not judged, as for practice and with cheats. */
  nb: Streak | null;
  nmnb: Streak | null;
  /**
   * What thprac did to the game at any time. Runs that used it do not belong into statistics and achievements. null if
   * the recorder did not look for it.
   */
  cheats: { state: "none" | "unknown" } | { state: "used"; names: Cheat[] } | null;
  /** Changes of the lives or the power that nothing explains. Only for the developers. null if not checked. */
  inconsistencies: number | null;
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
  /** Those that were not misses. */
  hits: (Moment & { outcome: "deathbomb" | "shielded" | "unknown" })[];
  inconsistencies: {
    tick: number;
    stage: number;
    frame: number;
    kind: "lives_lost" | "lives_gained" | "power_lost" | "power_kept" | "power_range";
  }[];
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
  /** null if it is not known. */
  deathbomb: boolean | null;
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
  "length" | "spell" | "life_piece" | "power_start" | "power_gained" | "hits"
>;
/**
 * As it may be stored: what versions 3 to 5 added is missing until a run is analyzed again. Do not show it as 0 or as
 * none.
 */
export type StoredStage = Omit<
  Older<Stage, "life_pieces" | "lives_at_end" | "lives" | "power" | "gaps" | "hits">,
  "sections" | "unassigned"
> & { sections: OlderSection[] | null; unassigned: Older<Counts, "hits"> };
export type StoredDetail = Omit<
  Older<Detail, "bombs" | "hits" | "inconsistencies">,
  "stages" | "bombs"
> & { stages: StoredStage[]; bombs?: Older<Bomb, "deathbomb">[] };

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
