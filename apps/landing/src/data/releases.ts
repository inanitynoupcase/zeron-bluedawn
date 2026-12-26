export const RELEASES_URL = "https://zeron.bluedawn.cloud/";
export const RELEASE_NOTES_URL = "https://github.com/inanitynoupcase/zeron-plus/releases/latest";
export const WIN_INSTALL_COMMAND = "irm https://zeron.bluedawn.cloud/install.ps1 | iex";
export const MAC_INSTALL_COMMAND = "curl -fsSL https://zeron.bluedawn.cloud/install.sh | sh";
export const INSTALL_COMMAND = "curl -fsSL https://zeron.sh/install.sh | sh";
export const PUBKEY_FINGERPRINT = "SHA256:+de301Avby9CoYS4RFZsKRIgEvBgHXS+jEix7aHB/3k";

export type Platform = "macos" | "windows" | "linux" | "ios" | "android";

export interface DesktopBuild {
  platform: Platform;
  name: string;
  detail: string;
  match: string;
  label: string;
  hint: string;
}

export const DESKTOP_BUILDS = {
  macos: {
    platform: "macos",
    name: "macOS",
    detail: "Apple silicon · dmg",
    match: "-macos-arm64.dmg",
    label: "Download for macOS",
    hint: "Apple silicon · DMG",
  },
  "macos-tar": {
    platform: "macos",
    name: "macOS",
    detail: "Apple silicon · app.tar.gz",
    match: "-macos-arm64-app.tar.gz",
    label: "Download for macOS",
    hint: "Apple silicon · App tarball",
  },
  windows: {
    platform: "windows",
    name: "Windows",
    detail: "x64 · installer",
    match: "-windows-x86_64-setup.exe",
    label: "Download for Windows",
    hint: "Windows x64 · Installer",
  },
  "windows-portable": {
    platform: "windows",
    name: "Windows",
    detail: "x64 · portable zip",
    match: "-windows-x86_64.zip",
    label: "Download for Windows",
    hint: "Windows x64 · Portable ZIP",
  },
} as const satisfies Record<string, DesktopBuild>;

export type BuildId = keyof typeof DESKTOP_BUILDS;
