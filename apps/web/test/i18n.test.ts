import { expect, test } from "vitest";
import i18n, { pickLocale } from "../app/i18n.ts";

test("picks the first supported language", () => {
  expect(pickLocale(["fr-FR", "en-US", "ja"])).toBe("en");
  expect(pickLocale(["zh-CN", "en"])).toBe("zh-Hans");
  expect(pickLocale(["zh-Hant-TW", "zh"])).toBe("zh-Hans");
  expect(pickLocale(["fr"])).toBe("en");
  expect(pickLocale([])).toBe("en");
});

test("every language has its own text and fills in variables", () => {
  const texts = (["ja", "en", "zh-Hans"] as const).map((lng) =>
    i18n.t("footer.version", { lng, version: "1.2" }),
  );
  expect(texts).toEqual(["バージョン 1.2", "Version 1.2", "版本 1.2"]);
});
