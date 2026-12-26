# Zeron+

Custom desktop build of [Zeron](https://github.com/zeronsh/zeron) for Windows x64 and macOS Apple Silicon (13+). Based on upstream `v0.3.39` with zero changes to `Cargo.toml` or `Cargo.lock`.

Download page and live checksums: [zeron.bluedawn.cloud](https://zeron.bluedawn.cloud)

## Install

### Quick install (recommended)

Downloads over HTTPS (avoiding browser SmartScreen and Gatekeeper quarantine flags), verifies the Ed25519 manifest signature and SHA-256 checksum, and preserves all existing Zeron data.

- **Windows x64 (PowerShell):**
  ```powershell
  irm https://zeron.bluedawn.cloud/install.ps1 | iex
  ```
- **macOS Apple Silicon (Terminal):**
  ```sh
  curl -fsSL https://zeron.bluedawn.cloud/install.sh | sh
  ```

### Direct downloads

Latest packages are on [GitHub Releases](https://github.com/inanitynoupcase/zeron-plus/releases/latest) and mirrored via 302 redirect on `zeron.bluedawn.cloud`:

- Windows x64 installer: `zeron-<version>-windows-x86_64-setup.exe`
- Windows x64 portable: `zeron-<version>-windows-x86_64.zip`
- macOS Apple Silicon: `zeron-<version>-macos-arm64.dmg` or `zeron-<version>-macos-arm64-app.tar.gz`

Linux and Intel Mac users should build from source below.

### Common scenarios

- **Fresh install:** Windows installs per-user into `%LOCALAPPDATA%\Programs\Zeron` (no admin required) with Start Menu shortcut and `zeron://` handler. macOS installs into `/Applications/Zeron.app` (falling back to `~/Applications/Zeron.app` if `/Applications` is not writable).
- **Upgrading from stock Zeron (`zeron.sh`) or an older custom build:** `Zeron+` keeps the same Windows `AppId` so it replaces the existing install in place without duplicate apps or database conflicts. All sessions, accounts, MCP servers, and settings stay untouched in `%LOCALAPPDATA%\Zeron` or `~/Library/Application Support/Zeron`. On Windows, if Zeron is running, `install.ps1` hot-swaps files without killing active sessions and tells you to restart when idle. Existing Beta channel selections still resolve via `/beta/manifest.json`.
- **Returning to stock Zeron:** Download and install from [zeron.sh](https://zeron.sh) over your existing installation. Your user data directory is preserved.

## Code signing transparency

This project does not purchase commercial code-signing certificates. Windows binaries are unsigned and macOS bundles are ad-hoc signed.

- If you download `.exe` manually on Windows: click **More info**, then **Run anyway** once. Subsequent in-app updates do not trigger SmartScreen.
- If you download `.dmg` manually on macOS: drag `Zeron.app` to `Applications`, then run `xattr -dr com.apple.quarantine /Applications/Zeron.app`. Because ad-hoc builds change binary hash each release, macOS may prompt again for Microphone or Keychain access after updates.
- Every release is built in public GitHub Actions (`.github/workflows/custom-release.yml`), verified with mandatory SHA-256 checksums, and signed with Ed25519 via `ssh-keygen -Y verify`.

Ed25519 public key fingerprint:

```text
SHA256:+de301Avby9CoYS4RFZsKRIgEvBgHXS+jEix7aHB/3k
```

## Changes vs upstream `v0.3.39`

| Area | Summary | Scope |
| --- | --- | --- |
| Rewind & revert | Hover Edit/Rewind on prompts, double-`Esc` picker, host-authoritative transcript truncation with `ProviderGate`, SHA-256 CAS file snapshots for selective revert with Undo. | Win + Mac |
| Files & preview | Click Windows paths, inline code, and outside-workspace images to preview in the right pane; atomic edit and save; Save Copy As (including binary files); read-only cross-device file search via `peer-search-roots.json`. | Win + Mac |
| HTML preview | Local `.html` files served over scoped loopback HTTP so WebView2 loads parent-relative assets (`../fonts/*.otf`) with proper `font/otf` MIME types. | Win + Mac |
| Session tabs | Chrome-style multi-session tabs, horizontal scroll from vertical mouse wheel, and `Ctrl+Tab` cycling across open tabs. | Win + Mac |
| Antigravity & ACP | CLI-only multi-account management (isolated temp HOME tokens), quota reset timers with date formatting, flattened grouped `configOptions` for ACP agents. | Win + Mac |
| Voice | Optional Gemini AI Studio cloud STT backend (`gemini-3.1-flash-lite`) configured in Settings -> Voice with API key stored locally. | Win + Mac |
| Updater | Fail-closed custom feed (never falls back to `edge.zeron.sh` or `latest.txt`), Ed25519 manifest signature verification, mandatory SHA-256 on all OSes, and active-session guard before restarting. | Win + Mac |
| Windows UX | In-window popups (`ZGX_POPUP_WINDOWS=0`) to avoid blank white frames, hidden background console spawns, file/image read timeouts, and `WouldBlock` RPC write buffering. | Windows |

## Build from source

Requires Rust (matching `rust-toolchain.toml`). Both workspace and desktop builds must stay locked against upstream manifests:

```sh
cargo build --release --locked -p zeron
cd apps/zgx && cargo build --release --locked --features beta
```

Packaging scripts live in `scripts/package-windows.ps1` and `scripts/package-zgx-macos.sh`. Release workflow is in `.github/workflows/custom-release.yml`.

## License & credit

MIT License (`LICENSE`), same as upstream [zeronsh/zeron](https://github.com/zeronsh/zeron). See `THIRD_PARTY_NOTICES.md` for bundled third-party licenses.
