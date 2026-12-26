import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import {
  DESKTOP_BUILDS,
  MAC_INSTALL_COMMAND,
  PUBKEY_FINGERPRINT,
  RELEASE_NOTES_URL,
  WIN_INSTALL_COMMAND,
} from "../src/data/releases.ts";

const page = (name: string) => readFileSync(new URL(`../dist/${name}`, import.meta.url), "utf8");
const fontDir = new URL("../dist/_astro/fonts/", import.meta.url);

describe("Zeron+ landing page, built", () => {
  const homePages = [
    { file: "index.html", lang: "en", canonical: "https://zeron.bluedawn.cloud/", marker: "Zeron+, built for daily desktop work" },
    { file: "vi.html", lang: "vi", canonical: "https://zeron.bluedawn.cloud/vi", marker: "tối ưu cho công việc hằng ngày" },
    { file: "zh.html", lang: "zh-Hans", canonical: "https://zeron.bluedawn.cloud/zh", marker: "为日常桌面开发而定制" },
  ] as const;

  test.each(homePages)("builds localized page $file with hreflang, switcher, and install hooks", ({ file, lang, canonical, marker }) => {
    const html = page(file);
    expect(html).toContain(`<html lang="${lang}"`);
    expect(html).toContain(`<link rel="canonical" href="${canonical}">`);
    expect(html).toContain('hreflang="en" href="https://zeron.bluedawn.cloud/"');
    expect(html).toContain('hreflang="vi" href="https://zeron.bluedawn.cloud/vi"');
    expect(html).toContain('hreflang="zh-Hans" href="https://zeron.bluedawn.cloud/zh"');
    expect(html).toContain('hreflang="x-default" href="https://zeron.bluedawn.cloud/"');
    expect(html).toContain("data-lang-switcher");
    expect(html).toContain(marker);
    expect(html).toContain(WIN_INSTALL_COMMAND);
    expect(html).toContain(MAC_INSTALL_COMMAND);
    expect(html).toContain(PUBKEY_FINGERPRINT);
    expect(html).toContain(RELEASE_NOTES_URL);
    for (const id of Object.keys(DESKTOP_BUILDS)) {
      expect(html, `${file}:${id}`).toContain(`data-asset-key="${id}"`);
    }
  });

  test("omits upstream telemetry, removes BlueDawn branding, and avoids em dashes across all pages", () => {
    for (const file of ["index.html", "vi.html", "zh.html", "404.html"]) {
      const html = page(file);
      expect(html, file).not.toContain("telemetry.js");
      expect(html, file).not.toContain("PostHog");
      expect(html, file).not.toContain("BlueDawn");
      expect(html, file).not.toContain("zeron-bluedawn");
      expect(html, file).not.toContain("\u2014");
    }
  });

  test("bundles latin Geist, Vietnamese Geist, and Geist Mono woff2 files", () => {
    const files = readdirSync(fontDir).filter((f) => f.endsWith(".woff2"));
    expect(files.length).toBeGreaterThanOrEqual(3);
  });

  test("builds 404 page for Zeron+", () => {
    const missing = page("404.html");
    expect(missing).toContain("Back to Zeron+");
    expect(missing).toContain('href="/"');
    expect(missing).toContain("data-lang-switcher");
  });
});
