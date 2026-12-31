import { createAuthClient } from "better-auth/react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSearchParams } from "react-router";

export const authClient = createAuthClient();

/** The login buttons. Both a success and a failure lead to the given path of this site. */
export function SignIn({ returnTo }: { returnTo: string }) {
  const { t } = useTranslation();
  const { isPending } = authClient.useSession();
  const [params] = useSearchParams();
  const [failed, setFailed] = useState(false);
  // The page is prerendered without a query, so the error must not appear before hydration.
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setError(params.get("error")), [params]);

  const signIn = async (provider: "google" | "discord") => {
    setFailed(false);
    // On success, this leaves the page.
    const result = await authClient.signIn.social({
      provider,
      callbackURL: returnTo,
      errorCallbackURL: returnTo,
    });
    if (result.error) {
      setFailed(true);
    }
  };

  return (
    <>
      <p>{t("login.restricted")}</p>
      {error === "not_allowed" && <p role="alert">{t("login.notAllowed")}</p>}
      {error === "email_not_verified" && <p role="alert">{t("login.emailNotVerified")}</p>}
      {(failed || (error && !["not_allowed", "email_not_verified"].includes(error))) && (
        <p role="alert">{t("login.failed")}</p>
      )}
      <button type="button" disabled={isPending} onClick={() => void signIn("google")}>
        {t("login.google")}
      </button>
      <button type="button" disabled={isPending} onClick={() => void signIn("discord")}>
        {t("login.discord")}
      </button>
    </>
  );
}
