import { describe, expect, test } from "vitest";
import { RELEASE_NOTES_URL } from "../data/releases.ts";
import { buildUrl, detectTarget, matchAssetId, targetUrl } from "./downloads.ts";

describe("detectTarget", () => {
  test.each([
    [{ platform: "MacIntel", userAgent: "Macintosh" }, "macos"],
    [{ platform: "Win32", userAgent: "Windows NT" }, "windows"],
    [{ userAgentData: { platform: "macOS" } }, "macos"],
    [{ userAgentData: { platform: "Windows" } }, "windows"],
  ])("desktop %j", (client, build) => {
    expect(detectTarget(client)).toEqual({ kind: "desktop", build });
  });

  test.each([
    [{ platform: "Linux x86_64", userAgent: "Linux" }],
    [{ platform: "Linux armv8l", userAgent: "Mozilla/5.0 (Linux; Android 16; Pixel 9)" }],
    [{ platform: "MacIntel", maxTouchPoints: 5 }],
    [{ platform: "iPhone" }],
    [{ userAgent: "Mozilla/5.0 (iPad)" }],
    [{}],
  ])("mobile, linux, or unknown stays on the table: %j", (client) => {
    expect(detectTarget(client)).toEqual({ kind: "table" });
  });
});

describe("urls and assets", () => {
  test("static fallback points to latest release", () => {
    expect(buildUrl("windows")).toBe(RELEASE_NOTES_URL);
    expect(targetUrl({ kind: "desktop", build: "macos" })).toBe("#downloads");
    expect(targetUrl({ kind: "table" })).toBeNull();
  });

  test("matches release asset suffixes cleanly", () => {
    expect(matchAssetId("zeron-0.3.39.3-windows-x86_64-setup.exe")).toBe("windows");
    expect(matchAssetId("zeron-0.3.39.3-windows-x86_64.zip")).toBe("windows-portable");
    expect(matchAssetId("zeron-0.3.39.3-macos-arm64.dmg")).toBe("macos");
    expect(matchAssetId("zeron-0.3.39.3-macos-arm64-app.tar.gz")).toBe("macos-tar");
    expect(matchAssetId("SHA256SUMS.txt")).toBeNull();
  });
});
