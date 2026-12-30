import { createAuthClient } from "better-auth/react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";

const authClient = createAuthClient();

export default function Login() {
  const { t } = useTranslation();
  const { data: session, isPending } = authClient.useSession();
  const [params] = useSearchParams();
  const [failed, setFailed] = useState(false);
  // The page is prerendered without a query, so the error must not appear before hydration.
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setError(params.get("error")), [params]);

  const signIn = async (provider: "google" | "discord") => {
    setFailed(false);
    // On success, this leaves the page.
    const result = await authClient.signIn.social({ provider, callbackURL: "/login", errorCallbackURL: "/login" });
    if (result.error) setFailed(true);
  };

  return (
    <main>
      <h1>{t("login.title")}</h1>
      {session ? (
        <>
          <p>{t("login.signedIn", { email: session.user.email })}</p>
          <button type="button" onClick={() => void authClient.signOut()}>{t("login.signOut")}</button>
          <Diagnostics />
        </>
      ) : (
        <>
          <p>{t("login.restricted")}</p>
          {error === "not_allowed" && <p role="alert">{t("login.notAllowed")}</p>}
          {error === "email_not_verified" && <p role="alert">{t("login.emailNotVerified")}</p>}
          {(failed || (error && !["not_allowed", "email_not_verified"].includes(error))) && <p role="alert">{t("login.failed")}</p>}
          <button type="button" disabled={isPending} onClick={() => void signIn("google")}>{t("login.google")}</button>
          <button type="button" disabled={isPending} onClick={() => void signIn("discord")}>{t("login.discord")}</button>
        </>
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
      if (!started.ok) throw new Error(`HTTP ${started.status}`);
      const { id } = (await started.json()) as { id: string };
      for (let i = 0; i < 15; i++) {
        await new Promise((resolve) => setTimeout(resolve, 2000));
        const res = await fetch("/api/diagnostics");
        if (res.ok && ((await res.json()) as { id: string | null }).id === id) return setState("ok");
      }
      throw new Error("Timed out");
    } catch (e) {
      console.error(e);
      setState("failed");
    }
  };

  return (
    <section>
      <button type="button" disabled={state === "running"} onClick={() => void run()}>{t("diagnostics.run")}</button>
      {state !== "idle" && <p role="status">{t(`diagnostics.${state}`)}</p>}
    </section>
  );
}
