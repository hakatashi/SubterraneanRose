import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { authClient, SignIn } from "../sign-in.tsx";

export default function Login() {
  const { t } = useTranslation();
  const { data: session } = authClient.useSession();

  return (
    <main>
      <h1>{t("login.title")}</h1>
      {session ? (
        <>
          <p>{t("login.signedIn", { email: session.user.email })}</p>
          <button type="button" onClick={() => void authClient.signOut()}>
            {t("login.signOut")}
          </button>
          <p>
            <Link to="/runs">{t("runs.title")}</Link>
          </p>
          <p>
            <Link to="/devices">{t("devices.title")}</Link>
          </p>
          <Diagnostics />
        </>
      ) : (
        <SignIn returnTo="/login" />
      )}
    </main>
  );
}

/** Checks that storage, the queue and the notifier of the environment work together. */
function Diagnostics() {
  const { t } = useTranslation();
  const [state, setState] = useState<"idle" | "running" | "ok" | "failed">("idle");

  const run = async () => {
    setState("running");
    try {
      const started = await fetch("/api/diagnostics", { method: "POST" });
      if (!started.ok) {
        throw new Error(`HTTP ${started.status}`);
      }
      const { id } = (await started.json()) as { id: string };
      for (let i = 0; i < 15; i++) {
        await new Promise((resolve) => setTimeout(resolve, 2000));
        const res = await fetch("/api/diagnostics");
        if (res.ok && ((await res.json()) as { id: string | null }).id === id) {
          return setState("ok");
        }
      }
      throw new Error("Timed out");
    } catch (e) {
      console.error(e);
      setState("failed");
    }
  };

  return (
    <section>
      <button type="button" disabled={state === "running"} onClick={() => void run()}>
        {t("diagnostics.run")}
      </button>
      {state !== "idle" && <p role="status">{t(`diagnostics.${state}`)}</p>}
    </section>
  );
}
