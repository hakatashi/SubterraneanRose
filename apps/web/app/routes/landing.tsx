import { useEffect, useState } from "react";
import { type Locale, pickLocale, translate } from "../i18n.ts";

export default function Landing() {
  // The page is prerendered in Japanese and switches after hydration.
  const [locale, setLocale] = useState<Locale>("ja");
  useEffect(() => {
    const picked = pickLocale(navigator.languages);
    setLocale(picked);
    document.documentElement.lang = picked;
  }, []);
  return (
    <main>
      <h1>SubterraneanRose</h1>
      <p>{translate(locale, "site.subtitle")}</p>
      <p>{translate(locale, "landing.status")}</p>
      <footer>{translate(locale, "footer.fanwork")}</footer>
    </main>
  );
}
