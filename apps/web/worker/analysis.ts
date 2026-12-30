/** What packages/analysis returns. */
export type Analysis = { version: number } & (
  | { status: "ok"; summary: Record<string, unknown>; detail: Record<string, unknown> }
  | { status: "invalid" | "unsupported_version" }
);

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
