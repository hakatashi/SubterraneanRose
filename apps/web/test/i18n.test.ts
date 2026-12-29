import { expect, test } from "vitest";
import { pickLocale, translate } from "../app/i18n.ts";

test("picks the first supported language", () => {
  expect(pickLocale(["fr-FR", "en-US", "ja"])).toBe("en");
  expect(pickLocale(["zh-CN"])).toBe("zh-Hans");
  expect(pickLocale(["zh-Hant-TW", "zh"])).toBe("zh-Hans");
  expect(pickLocale(["fr"])).toBe("en");
  expect(pickLocale([])).toBe("en");
});

test("fills in variables", () => {
  expect(translate("ja", "footer.version", { version: "1.2" })).toContain("1.2");
});
