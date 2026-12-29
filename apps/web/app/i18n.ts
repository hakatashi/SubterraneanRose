import en from "./messages/en.json";
import ja from "./messages/ja.json";
import zhHans from "./messages/zh-Hans.json";

const messages = { ja, en, "zh-Hans": zhHans };
export type Locale = keyof typeof messages;
export type MessageKey = keyof typeof ja;

/** Choose a locale from the browser's preference list. Only Simplified Chinese is available for now. */
export function pickLocale(preferred: readonly string[]): Locale {
  for (const tag of preferred) {
    const language = tag.toLowerCase().split("-")[0];
    if (language === "ja" || language === "en") return language;
    if (language === "zh") return "zh-Hans";
  }
  return "en";
}

export function translate(locale: Locale, key: MessageKey, vars: Record<string, string | number> = {}): string {
  return messages[locale][key].replace(/\{(\w+)\}/g, (whole, name: string) => String(vars[name] ?? whole));
}
