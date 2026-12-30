import { useTranslation } from "react-i18next";

export default function Landing() {
  const { t } = useTranslation();
  return (
    <main>
      <h1>SubterraneanRose</h1>
      <p>{t("site.subtitle")}</p>
      <p>{t("landing.status")}</p>
      <footer>{t("footer.fanwork")}</footer>
    </main>
  );
}
