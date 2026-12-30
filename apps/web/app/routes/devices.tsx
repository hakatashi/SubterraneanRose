import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { authClient, SignIn } from "../sign-in.tsx";

interface DeviceRow {
  id: string;
  name: string;
  createdAt: string;
  lastUsedAt: string | null;
}

export default function Devices() {
  const { t } = useTranslation();
  const { data: session, isPending } = authClient.useSession();
  return (
    <main>
      <h1>{t("devices.title")}</h1>
      {session ? (
        <DeviceList key={session.user.id} />
      ) : (
        !isPending && <SignIn returnTo="/devices" />
      )}
    </main>
  );
}

/** The PCs that can send records to the account. */
function DeviceList() {
  const { t, i18n } = useTranslation();
  const [devices, setDevices] = useState<DeviceRow[] | null>(null);
  const [failed, setFailed] = useState(false);

  const load = useCallback(async () => {
    const res = await fetch("/api/devices");
    if (!res.ok) {
      throw new Error(`HTTP ${res.status}`);
    }
    setDevices(((await res.json()) as { devices: DeviceRow[] }).devices);
  }, []);
  const attempt = useCallback(async (action: () => Promise<void>) => {
    setFailed(false);
    try {
      await action();
    } catch (e) {
      console.error(e);
      setFailed(true);
    }
  }, []);
  useEffect(() => void attempt(load), [attempt, load]);

  const revoke = (device: DeviceRow) => {
    if (!window.confirm(t("devices.confirm", { name: device.name }))) {
      return;
    }
    void attempt(async () => {
      const res = await fetch(`/api/devices/${device.id}`, { method: "DELETE" });
      // Already revoked, for example in another tab.
      if (!res.ok && res.status !== 404) {
        throw new Error(`HTTP ${res.status}`);
      }
      await load();
    });
  };
  const date = (iso: string) => new Date(iso).toLocaleDateString(i18n.language);

  return (
    <>
      {failed && <p role="alert">{t("devices.failed")}</p>}
      {devices?.length === 0 && <p>{t("devices.none")}</p>}
      <ul>
        {devices?.map((device) => (
          <li key={device.id}>
            <strong>{device.name}</strong> {t("devices.added", { date: date(device.createdAt) })}{" "}
            {device.lastUsedAt
              ? t("devices.lastUsed", { date: date(device.lastUsedAt) })
              : t("devices.neverUsed")}{" "}
            <button type="button" onClick={() => revoke(device)}>
              {t("devices.revoke")}
            </button>
          </li>
        ))}
      </ul>
    </>
  );
}
