import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, useSearchParams } from "react-router";
import { authClient, SignIn } from "../sign-in.tsx";

type State = "loading" | "pending" | "approved" | "denied" | "unusable" | "failed";

/** The sender opens this page with the code that it shows, to connect the PC to an account. */
export default function Device() {
  const { t } = useTranslation();
  const { data: session, isPending } = authClient.useSession();
  const [params] = useSearchParams();
  // The page is prerendered without a query, so the code must not appear before hydration.
  const [code, setCode] = useState<string | null>(null);
  useEffect(() => setCode(params.get("user_code") ?? ""), [params]);

  return (
    <main>
      <h1>{t("device.title")}</h1>
      {code === null || isPending ? (
        <p role="status">{t("device.loading")}</p>
      ) : !session ? (
        <SignIn returnTo={`/device?user_code=${encodeURIComponent(code)}`} />
      ) : (
        <Approval key={`${session.user.id} ${code}`} code={code} email={session.user.email} />
      )}
    </main>
  );
}

function Approval({ code, email }: { code: string; email: string }) {
  const { t } = useTranslation();
  const [state, setState] = useState<State>("loading");
  const [name, setName] = useState("PC");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let current = true;
    // Opening the code while logged in reserves it, so that nobody else can answer.
    void (async (): Promise<State> => {
      const res = await fetch(`/api/auth/device?user_code=${encodeURIComponent(code)}`);
      if (res.status === 400) {
        return "unusable";
      }
      if (!res.ok) {
        return "failed";
      }
      const body = (await res.json()) as { status: string; client_id?: string };
      // The application is only told to the person who reserved the code.
      if (!body.client_id) {
        return "unusable";
      }
      // After an approval, the code remains until the PC has fetched its token.
      return body.status === "pending" || body.status === "approved" ? body.status : "unusable";
    })()
      .catch((): State => "failed")
      .then((s) => current && setState(s));
    return () => void (current = false);
  }, [code]);

  const answer = async (path: string, body: object, next: State) => {
    setBusy(true);
    const res = await fetch(path, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    }).catch(() => null);
    setBusy(false);
    setState(res?.ok ? next : res?.status === 400 ? "unusable" : "failed");
  };

  if (state !== "pending") {
    return (
      <>
        <p role={state === "unusable" || state === "failed" ? "alert" : "status"}>
          {t(`device.${state}`)}
        </p>
        {(state === "approved" || state === "unusable") && (
          <p>
            <Link to="/devices">{t("devices.title")}</Link>
          </p>
        )}
      </>
    );
  }
  return (
    <form
      onSubmit={(e) => (
        e.preventDefault(),
        void answer("/api/devices/approve", { userCode: code, name }, "approved")
      )}
    >
      <p>{t("device.question", { email })}</p>
      <p>{t("device.compare")}</p>
      <p>
        <strong>{code}</strong>
      </p>
      <p>
        <label>
          {t("device.name")}{" "}
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
            pattern=".*\S.*"
            maxLength={50}
          />
        </label>
      </p>
      <button type="submit" disabled={busy}>
        {t("device.approve")}
      </button>
      <button
        type="button"
        disabled={busy}
        onClick={() => void answer("/api/auth/device/deny", { userCode: code }, "denied")}
      >
        {t("device.deny")}
      </button>
    </form>
  );
}
