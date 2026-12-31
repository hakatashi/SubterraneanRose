import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { RunOverview } from "../../worker/runs.ts";
import { RunTable } from "../run-result.tsx";
import { authClient, SignIn } from "../sign-in.tsx";

export default function Runs() {
  const { t } = useTranslation();
  const { data: session, isPending } = authClient.useSession();
  return (
    <main>
      <h1>{t("runs.title")}</h1>
      {session ? <RunList key={session.user.id} /> : !isPending && <SignIn returnTo="/runs" />}
    </main>
  );
}

function RunList() {
  const { t } = useTranslation();
  const [list, setList] = useState<{ runs: RunOverview[]; more: boolean } | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  /** Replaces the list, or adds to it what came before the given run. */
  const load = useCallback(async (before?: string) => {
    setBusy(true);
    setFailed(false);
    try {
      const res = await fetch(`/api/runs${before ? `?before=${encodeURIComponent(before)}` : ""}`);
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`);
      }
      const { runs, more } = (await res.json()) as { runs: RunOverview[]; more: boolean };
      setList((old) => ({ runs: before && old ? [...old.runs, ...runs] : runs, more }));
    } catch (e) {
      console.error(e);
      setFailed(true);
    }
    setBusy(false);
  }, []);
  useEffect(() => void load(), [load]);

  return (
    <>
      {!list && !failed && <p role="status">{t("run.loading")}</p>}
      {failed && <p role="alert">{t("runs.failed")}</p>}
      {list &&
        (list.runs.length ? (
          <>
            <RunTable runs={list.runs} />
            <p>{t("run.aboutLostBombs")}</p>
          </>
        ) : (
          <p>{t("runs.none")}</p>
        ))}
      {list?.more && (
        <button type="button" disabled={busy} onClick={() => void load(list.runs.at(-1)?.id)}>
          {t("runs.older")}
        </button>
      )}
    </>
  );
}
