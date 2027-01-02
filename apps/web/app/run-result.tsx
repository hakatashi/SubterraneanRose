import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import type { Cheat, Counts, StoredStage } from "../worker/analysis.ts";
import type { RunOverview, RunResult } from "../worker/runs.ts";
import thpracLicense from "../../../packages/sections/LICENSE-thprac?raw";
import type { Locale } from "./i18n.ts";
import { sectionKind, sectionName } from "./section-name.ts";

const KINDS = ["full", "continued", "practice", "spell_practice", "thprac", "replay"] as const;
const ENDS = ["clear", "gameover", "retry", "title", "exit", "unknown"] as const;
const CHEATS = ["invincible", "lives", "power", "time", "bomb"] as const satisfies Cheat[];
const ERRORS = ["invalid_log", "unsupported_version", "too_large", "internal_error"] as const;
/** Newer MODs may send values that this version does not know. */
const pick = <T extends string>(known: readonly T[], value: string | null | undefined) =>
  known.find((k) => k === value);

/** Three cells. A value that is not known must not look like 0. */
function CountCells({ counts }: { counts: Partial<Counts> }) {
  const { t } = useTranslation();
  const { lost_bombs: lost, misses, bombs } = counts;
  return (
    <>
      <td>
        {!lost
          ? t("run.unknown")
          : lost.unknown_misses
            ? t("run.lostBombsPartly", { known: lost.known, misses: lost.unknown_misses })
            : lost.known}
      </td>
      <td>{misses ?? t("run.unknown")}</td>
      <td>{bombs ?? t("run.unknown")}</td>
    </>
  );
}

function CountHeaders() {
  const { t } = useTranslation();
  return (
    <>
      <th>{t("run.lostBombs")}</th>
      <th>{t("run.misses")}</th>
      <th>{t("run.bombs")}</th>
    </>
  );
}

function useLabels() {
  const { t, i18n } = useTranslation();
  return {
    received: (run: RunOverview) => new Date(run.createdAt).toLocaleString(i18n.language),
    kind: ({ summary }: RunOverview) => {
      const kind = pick(KINDS, summary?.kind);
      return kind ? t(`runKind.${kind}`) : t("run.unknown");
    },
    end: ({ summary }: RunOverview) =>
      // The log of a game that ended abnormally has no end.
      t(
        summary?.end === null
          ? "runEnd.crashed"
          : `runEnd.${pick(ENDS, summary?.end) ?? "unknown"}`,
      ),
  };
}

/** Nothing for a run whose recorder did not look for cheats. */
function CheatNote({ summary }: { summary: RunOverview["summary"] }) {
  const { t, i18n } = useTranslation();
  const cheats = summary?.cheats;
  if (cheats?.state === "unknown") {
    return t("run.cheatsUnknown");
  }
  if (cheats?.state !== "used") {
    return null;
  }
  const names = CHEATS.filter((c) => cheats.names.includes(c)).map((c) => t(`cheat.${c}`));
  return t("run.cheatsUsed", {
    names: new Intl.ListFormat(i18n.language, { type: "unit" }).format(names),
  });
}

const isDamaged = ({ summary }: RunOverview) => !!(summary?.gaps || summary?.skipped);

export function RunTable({ runs }: { runs: RunOverview[] }) {
  const { t } = useTranslation();
  const label = useLabels();
  return (
    <table>
      <thead>
        <tr>
          <th>{t("runs.received")}</th>
          <th>{t("run.status")}</th>
          <th>{t("run.kind")}</th>
          <th>{t("run.end")}</th>
          <CountHeaders />
          <th>{t("run.notes")}</th>
        </tr>
      </thead>
      <tbody>
        {runs.map((run) => (
          <tr key={run.id}>
            <td>
              <Link to={`/runs/${run.id}`}>{label.received(run)}</Link>
            </td>
            <td>{t(`run.${run.status}`)}</td>
            {run.status === "done" && run.summary ? (
              <>
                <td>{label.kind(run)}</td>
                <td>{label.end(run)}</td>
                <CountCells counts={run.summary} />
                <td>
                  {isDamaged(run) && <div>{t("run.incomplete")}</div>}
                  <CheatNote summary={run.summary} />
                </td>
              </>
            ) : (
              <td colSpan={6} />
            )}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function RunDetail({ run }: { run: RunResult }) {
  const { t } = useTranslation();
  const label = useLabels();
  const error = pick(ERRORS, run.error) ?? "internal_error";
  return (
    <>
      <p>
        {t("runs.received")}: {label.received(run)}
      </p>
      <p>
        {t("run.status")}: {t(`run.${run.status}`)}
      </p>
      {run.replay && (
        <p>
          <a href={`/api/runs/${encodeURIComponent(run.id)}/replay`} download>
            {t("run.downloadReplay")}
          </a>
          {run.replay === "partial" && ` ${t("run.partialReplay")}`}
        </p>
      )}
      {run.status === "pending" && <p>{t("run.pendingHelp")}</p>}
      {run.status === "failed" && <p>{t(`runError.${error}`)}</p>}
      {run.status === "done" && run.summary && (
        <>
          <p>
            {t("run.kind")}: {label.kind(run)}
          </p>
          <p>
            {t("run.end")}: {label.end(run)}
          </p>
          {isDamaged(run) && (
            <p>
              <strong>{t("run.incomplete")}</strong>
            </p>
          )}
          {run.summary.cheats && run.summary.cheats.state !== "none" && (
            <p>
              <strong>
                <CheatNote summary={run.summary} />
              </strong>
            </p>
          )}
          <table>
            <thead>
              <tr>
                <CountHeaders />
              </tr>
            </thead>
            <tbody>
              <tr>
                <CountCells counts={run.summary} />
              </tr>
            </tbody>
          </table>
          <p>{t("run.aboutLostBombs")}</p>
          {run.detail ? (
            <>
              {/* A stage can appear twice, so its number is not unique. */}
              {run.detail.stages.map((stage, i) => (
                <StageTable key={i} stage={stage} difficulty={run.summary?.difficulty} />
              ))}
              <details>
                <summary>{t("run.aboutSectionNames")}</summary>
                <pre>{thpracLicense}</pre>
              </details>
            </>
          ) : (
            <p>{t("run.noDetail")}</p>
          )}
        </>
      )}
    </>
  );
}

function SectionName({ id, difficulty }: { id: string; difficulty: number | null | undefined }) {
  const { t, i18n } = useTranslation();
  const kind = sectionKind(id);
  return (
    <>
      {(kind === "midboss" || kind === "boss") && <small>{t(`sectionKind.${kind}`)} </small>}
      {sectionName(id, difficulty, i18n.language as Locale)}
    </>
  );
}

function StageTable({
  stage,
  difficulty,
}: {
  stage: StoredStage;
  difficulty: number | null | undefined;
}) {
  const { t } = useTranslation();
  const { misses, bombs } = stage.unassigned;
  return (
    <section>
      <h2>{stage.stage === 7 ? t("run.extra") : t("run.stage", { stage: stage.stage })}</h2>
      {!stage.complete && <p>{t("run.stageIncomplete")}</p>}
      {!stage.sections && <p>{t("run.noSections")}</p>}
      <table>
        <thead>
          <tr>
            <th>{t("run.section")}</th>
            <CountHeaders />
            <th>{t("run.notes")}</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <th>{t("run.total")}</th>
            <CountCells counts={stage} />
            <td />
          </tr>
          {stage.sections?.map((section) => (
            <tr key={section.id}>
              <th>
                <SectionName id={section.id} difficulty={difficulty} />
              </th>
              {section.passed ? (
                <CountCells counts={section} />
              ) : (
                <td colSpan={3}>{t(section.passed === false ? "run.notPassed" : "run.unknown")}</td>
              )}
              <td>{section.incomplete && t("run.incomplete")}</td>
            </tr>
          ))}
          {stage.sections && misses + bombs > 0 && (
            <tr>
              <th>{t("run.unassigned")}</th>
              <CountCells counts={stage.unassigned} />
              <td />
            </tr>
          )}
        </tbody>
      </table>
    </section>
  );
}
