import { readFileSync } from "node:fs";

const SAMPLES = new URL("../../../packages/event-format/samples/", import.meta.url);

interface StageFiles {
  files: { layout: string; size: number; regions: { at: number; script?: true }[] }[];
}
const { stages: STAGES } = JSON.parse(
  readFileSync(new URL("../../../packages/sections/th11.json", import.meta.url), "utf8"),
) as { stages: StageFiles[] };

/**
 * About the size and the number of rows of a log of 6 stages of th11, with made-up values. Lives and power only change
 * in ways the game allows. Otherwise, the analysis would report thousands of inconsistencies and take longer.
 */
export function largeLog(): string {
  let seed = 1;
  const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
  const [header] = readFileSync(new URL("continued.log", SAMPLES), "utf8").split("\n");
  const rows = [header!];
  let tick = 600;
  // One miss in each stage.
  let lives = 7;
  let power = 60;
  for (let stage = 1; stage <= 6; stage++) {
    // Real scripts, so that the analysis has to find the sections.
    const { layout, size, regions } = STAGES[stage - 1]!.files[0]!;
    const script = regions.find((r) => r.script)!.at;
    for (let frame = 1; frame <= 15_000; frame++, tick++) {
      const now: string[] = [];
      if (frame === 1) {
        now.push(`ecl\t0\t${layout}`, "player\t1", "bombing\t0");
        now.push(`lives\t${lives}`, "life_pieces\t0");
      }
      if (random(9) === 0) {
        now.push(`keys\t${random(512)}`);
      }
      if (random(40) === 0) {
        now.push(`main\t0\t${script + random(size - script)}\t${random(5000)}.000`);
        if (frame > 7500) {
          now.push(`boss\t0\t0\t${regions[random(regions.length)]!.at}`);
        }
      }
      if (frame === 8992) {
        now.push("player\t4");
      }
      if (frame === 9000) {
        now.push("player\t2", `lives\t${lives - 1}`);
        now.push(`miss\tplayer=4>2\tlives=${lives}>${lives - 1}\tpower=${power}\tbombing=0`);
        lives--;
      }
      if (frame === 9003) {
        power = Math.max(power - 20, 0);
      }
      if (frame === 9050) {
        now.push("player\t1");
      }
      if (frame % 10 === 0) {
        // The miss says the power of this frame, so no item here.
        if (random(20) === 0 && frame !== 9000) {
          power = Math.min(power + 1, 80);
        }
        now.push(
          `sample\t${tick * 97}\t5000000\t0\t${tick >> 5}\t${power}\t${random(368) - 184}.${100 + random(900)}\t${random(448)}.${100 + random(900)}`,
        );
        if (frame > 7500) {
          now.push(`boss_hp\t0\t${random(20_000)}`, `timer\t0\t${3600 - (frame % 3600)}`);
        }
      }
      if (now.length) {
        rows.push(`f\t${tick}\t${stage}\t${frame}`, ...now);
      }
    }
  }
  return `${rows.join("\n")}\nend\tclear\n`;
}
