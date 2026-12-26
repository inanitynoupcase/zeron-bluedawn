import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import {
  DESKTOP_BUILDS,
  MAC_INSTALL_COMMAND,
  PUBKEY_FINGERPRINT,
  RELEASE_NOTES_URL,
  WIN_INSTALL_COMMAND,
} from "../src/data/releases.ts";

const page = (name: string) => readFileSync(new URL(`../dist/${name}`, import.meta.url), "utf8");
const home = page("index.html");

describe("Zeron+ landing page, built", () => {
  test("includes quick install commands and all four desktop asset hooks", () => {
    expect(home).toContain(WIN_INSTALL_COMMAND);
    expect(home).toContain(MAC_INSTALL_COMMAND);
    expect(home).toContain(PUBKEY_FINGERPRINT);
    expect(home).toContain(RELEASE_NOTES_URL);
    for (const id of Object.keys(DESKTOP_BUILDS)) {
      expect(home, id).toContain(`data-asset-key="${id}"`);
    }
  });

  test("omits upstream telemetry, removes BlueDawn branding, and avoids em dashes", () => {
    expect(home).not.toContain("telemetry.js");
    expect(home).not.toContain("PostHog");
    expect(home).not.toContain("BlueDawn");
    expect(home).not.toContain("zeron-bluedawn");
    expect(home).not.toContain("\u2014");
    expect(page("404.html")).not.toContain("\u2014");
  });

  test("builds 404 page for Zeron+", () => {
    const missing = page("404.html");
    expect(missing).toContain("Back to Zeron+");
    expect(missing).toContain('href="/"');
  });
});
