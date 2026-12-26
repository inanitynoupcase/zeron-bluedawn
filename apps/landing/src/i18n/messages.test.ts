import { describe, expect, test } from "vitest";
import {
  LOCALES,
  MESSAGES,
  detectBrowserLocale,
  lookupMessage,
  resolveInitialLocale,
} from "./messages.ts";

function collectLeafPaths(value: unknown, prefix = ""): string[] {
  if (typeof value === "string") return [prefix];
  if (Array.isArray(value)) {
    return value.flatMap((item, idx) => collectLeafPaths(item, `${prefix}.${idx}`));
  }
  if (value && typeof value === "object") {
    return Object.entries(value as Record<string, unknown>).flatMap(([k, v]) =>
      collectLeafPaths(v, prefix ? `${prefix}.${k}` : k),
    );
  }
  return [];
}

describe("i18n messages", () => {
  const enPaths = collectLeafPaths(MESSAGES.en).sort();

  test("all locales have matching keys, non-empty strings, no em dashes, and no BlueDawn branding", () => {
    for (const locale of LOCALES) {
      const paths = collectLeafPaths(MESSAGES[locale]).sort();
      expect(paths, `key parity for ${locale}`).toEqual(enPaths);
      for (const path of paths) {
        const text = lookupMessage(locale, path);
        expect(text, `${locale}:${path}`).toBeTypeOf("string");
        expect(text!.trim().length, `${locale}:${path} empty`).toBeGreaterThan(0);
        expect(text!, `${locale}:${path} em dash`).not.toContain("\u2014");
        expect(text!, `${locale}:${path} BlueDawn`).not.toMatch(/bluedawn/i);
      }
    }
  });

  test("detectBrowserLocale picks vi, zh, or falls back to en", () => {
    expect(detectBrowserLocale(["vi-VN", "en-US"])).toBe("vi");
    expect(detectBrowserLocale(["zh-CN", "en"])).toBe("zh");
    expect(detectBrowserLocale(["zh-Hans"])).toBe("zh");
    expect(detectBrowserLocale(["fr-FR", "vi"])).toBe("vi");
    expect(detectBrowserLocale(["en-US", "vi-VN"])).toBe("en");
    expect(detectBrowserLocale(["ja-JP"])).toBe("en");
    expect(detectBrowserLocale([])).toBe("en");
  });

  test("resolveInitialLocale obeys path > query > storage > browser", () => {
    expect(resolveInitialLocale({ pathname: "/vi", search: "?lang=en", stored: "zh", languages: ["en-US"] })).toBe("vi");
    expect(resolveInitialLocale({ pathname: "/vi/", languages: ["en-US"] })).toBe("vi");
    expect(resolveInitialLocale({ pathname: "/zh", search: "?lang=en", stored: "vi", languages: ["en-US"] })).toBe("zh");
    expect(resolveInitialLocale({ pathname: "/zh.html", languages: ["en-US"] })).toBe("zh");
    expect(resolveInitialLocale({ pathname: "/", search: "?lang=vi", stored: "zh", languages: ["en-US"] })).toBe("vi");
    expect(resolveInitialLocale({ pathname: "/", stored: "zh", languages: ["vi-VN"] })).toBe("zh");
    expect(resolveInitialLocale({ pathname: "/", stored: "invalid", languages: ["vi-VN", "en"] })).toBe("vi");
    expect(resolveInitialLocale({ pathname: "/", languages: ["zh-TW"] })).toBe("zh");
    expect(resolveInitialLocale({ pathname: "/", languages: ["de-DE"] })).toBe("en");
  });
});
