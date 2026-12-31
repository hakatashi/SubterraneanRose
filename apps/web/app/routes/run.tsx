import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, useParams } from "react-router";
import type { RunResult } from "../../worker/runs.ts";
import { RunDetail } from "../run-result.tsx";
import { authClient, SignIn } from "../sign-in.tsx";

export default function Run() {
  const { t } = useTranslation();
  const { data: session, isPending } = authClient.useSession();
  const { id = "" } = useParams();
  return (
    <main>
      <h1>{t("run.title")}</h1>
      {session ? (
        <>
          <p>
            <Link to="/runs">{t("runs.title")}</Link>
          </p>
          <Loader key={`${session.user.id} ${id}`} id={id} />
        </>
      ) : (
        !isPending && <SignIn returnTo={`/runs/${encodeURIComponent(id)}`} />
      )}
    </main>
  );
}

function Loader({ id }: { id: string }) {
  const { t } = useTranslation();
  const [run, setRun] = useState<RunResult | "loading" | "notFound" | "failed">("loading");

  useEffect(() => {
    let current = true;
    void (async () => {
      const res = await fetch(`/api/runs/${encodeURIComponent(id)}`);
      if (res.status === 404) {
        return "notFound";
      }
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`);
      }
      return (await res.json()) as RunResult;
    })()
      .catch((e: unknown) => {
        console.error(e);
        return "failed" as const;
      })
      .then((result) => current && setRun(result));
    return () => void (current = false);
  }, [id]);

  if (run === "loading") {
    return <p role="status">{t("run.loading")}</p>;
  }
  if (run === "notFound" || run === "failed") {
    return <p role="alert">{t(run === "failed" ? "runs.failed" : "run.notFound")}</p>;
  }
  return <RunDetail run={run} />;
}
