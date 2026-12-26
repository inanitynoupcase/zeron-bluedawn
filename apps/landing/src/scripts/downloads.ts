import { MESSAGES } from "../i18n/messages.ts";
import { detectTarget, matchAssetId } from "../lib/downloads.ts";
import { getCurrentLocale } from "./i18n.ts";

const target = detectTarget(navigator);

function applyDownloadLabels(): void {
  const t = MESSAGES[getCurrentLocale()];
  for (const link of document.querySelectorAll<HTMLAnchorElement>("[data-download]")) {
    const text = link.querySelector("[data-download-label]");
    if (target.kind === "desktop") {
      const build = t.downloads.builds[target.build];
      link.dataset.os = target.build;
      link.title = build.hint;
      link.setAttribute("aria-label", `${build.label} (${build.hint})`);
      if (text) {
        text.textContent = link.dataset.download === "long" ? build.label : t.nav.download;
      }
    } else if (text) {
      text.textContent = link.dataset.download === "long" ? t.downloads.downloadBtn : t.nav.download;
    }
  }
}

applyDownloadLabels();
window.addEventListener("zeron:localechange", applyDownloadLabels);

interface ReleaseArtifact {
  name: string;
  platform?: string;
  bytes?: number;
  sha256?: string;
  url?: string;
}

interface ReleaseInfo {
  version?: string;
  baseVersion?: string;
  releaseUrl?: string;
  pubkeyFingerprint?: string;
  artifacts?: ReleaseArtifact[];
}

const fmtBytes = (n?: number) => (!n || n <= 0 ? "" : `${(n / (1024 * 1024)).toFixed(1)} MB`);

fetch("/release-info.json", { credentials: "omit", cache: "no-store" })
  .then(async (response) => {
    if (!response.ok) return;
    const info = (await response.json()) as ReleaseInfo;
    if (info.version) {
      for (const el of document.querySelectorAll<HTMLElement>("[data-release-version]")) {
        el.textContent = `v${info.version}`;
        const wrap = el.closest<HTMLElement>(".version");
        if (wrap) wrap.hidden = false;
      }
    }
    if (info.baseVersion) {
      for (const el of document.querySelectorAll<HTMLElement>("[data-base-version]")) {
        el.textContent = `v${info.baseVersion}`;
      }
    }
    if (info.pubkeyFingerprint) {
      for (const el of document.querySelectorAll<HTMLElement>("[data-pubkey-fp]")) {
        el.textContent = info.pubkeyFingerprint;
      }
    }
    if (info.releaseUrl) {
      for (const el of document.querySelectorAll<HTMLAnchorElement>("[data-release-notes]")) {
        el.href = info.releaseUrl;
      }
    }
    if (!Array.isArray(info.artifacts)) return;

    const checksumList = document.querySelector<HTMLElement>("[data-checksums]");
    if (checksumList) {
      checksumList.textContent = "";
      checksumList.dataset.checksumsLoaded = "true";
    }

    for (const artifact of info.artifacts) {
      const id = matchAssetId(artifact.name);
      if (id && artifact.url) {
        for (const link of document.querySelectorAll<HTMLAnchorElement>(`[data-asset-key="${id}"]`)) {
          link.href = artifact.url;
        }
        const sizeLabel = fmtBytes(artifact.bytes);
        if (sizeLabel) {
          for (const span of document.querySelectorAll<HTMLElement>(`[data-asset-size="${id}"]`)) {
            span.textContent = sizeLabel;
          }
        }
      }
      if (checksumList && artifact.sha256) {
        const li = document.createElement("li");
        const nameRow = document.createElement("div");
        nameRow.className = "sum-head";
        const a = document.createElement("a");
        a.href = artifact.url || "#";
        a.textContent = artifact.name;
        const meta = document.createElement("span");
        meta.className = "detail";
        meta.textContent = [artifact.platform, fmtBytes(artifact.bytes)].filter(Boolean).join(" · ");
        nameRow.append(a, meta);
        const code = document.createElement("code");
        code.className = "sum-hash";
        code.textContent = artifact.sha256;
        li.append(nameRow, code);
        checksumList.append(li);
      }
    }
  })
  .catch(() => {});
