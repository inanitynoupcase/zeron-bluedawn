import { DESKTOP_BUILDS, RELEASE_NOTES_URL, type BuildId } from "../data/releases.ts";

export interface Client {
  userAgent?: string;
  platform?: string;
  maxTouchPoints?: number;
  userAgentData?: { platform?: string; mobile?: boolean };
}

export type Target =
  | { kind: "desktop"; build: BuildId }
  | { kind: "table" };

export function detectTarget(client: Client): Target {
  const ua = client.userAgent ?? "";
  const platform = client.userAgentData?.platform || client.platform || "";
  const mobile =
    /Android|iPhone|iPad|iPod/i.test(ua) ||
    /Android/i.test(platform) ||
    client.userAgentData?.mobile === true ||
    (/Mac/i.test(platform) && (client.maxTouchPoints ?? 0) > 1);
  if (mobile) return { kind: "table" };
  if (/Win/i.test(platform)) return { kind: "desktop", build: "windows" };
  if (/Mac/i.test(platform)) return { kind: "desktop", build: "macos" };
  return { kind: "table" };
}

export function buildUrl(_build: BuildId): string {
  return RELEASE_NOTES_URL;
}

export function targetUrl(target: Target): string | null {
  return target.kind === "desktop" ? `#downloads` : null;
}

export function matchAssetId(name: string): BuildId | null {
  for (const [id, build] of Object.entries(DESKTOP_BUILDS) as [BuildId, (typeof DESKTOP_BUILDS)[BuildId]][]) {
    if (name.endsWith(build.match)) return id;
  }
  return null;
}
