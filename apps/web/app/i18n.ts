import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import en from "./locales/en.json";
import ja from "./locales/ja.json";
import zhHans from "./locales/zh-Hans.json";

export type Locale = "ja" | "en" | "zh-Hans";

declare module "i18next" {
  interface CustomTypeOptions {
    resources: { translation: typeof ja };
    keySeparator: false;
  }
}

/**
 * Choose a locale from the browser's preference list. Only Simplified Chinese is available for now.
 * i18next would look for exact matches first, and choose English for ["zh-CN", "en"].
 */
export function pickLocale(preferred: readonly string[]): Locale {
  for (const tag of preferred) {
    const language = tag.toLowerCase().split("-")[0];
    if (language === "ja" || language === "en") {
      return language;
    }
    if (language === "zh") {
      return "zh-Hans";
    }
  }
  return "en";
}

// Nothing is loaded, so this has finished when it returns.
void i18next.use(initReactI18next).init({
  // The pages are prerendered in Japanese. The browser switches the language after hydration.
  lng: "ja",
  fallbackLng: "en",
  resources: {
    ja: { translation: ja },
    en: { translation: en },
    "zh-Hans": { translation: zhHans },
  },
  keySeparator: false, // Keys such as "site.subtitle" are flat.
  initAsync: false,
  interpolation: { escapeValue: false }, // React escapes the text.
});

export default i18next;
