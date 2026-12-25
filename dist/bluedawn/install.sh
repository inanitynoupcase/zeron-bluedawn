#!/bin/sh
set -eu

BASE_URL="${ZERON_BASE_URL:-https://zeron.bluedawn.cloud}"
BASE_URL="${BASE_URL%/}"
FEED_URL="$BASE_URL/mac"
UPDATE_PUBKEY="ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIdcJw0wwQMef++A5anyiVE/+6vl0JbZD7F6lbjeyQbS zeron-bluedawn-update"
FORCE=0

for arg in "$@"; do
  case "$arg" in
    --force) FORCE=1 ;;
    -h|--help)
      echo "Usage: install.sh [--force]"
      echo "Installs or updates Zeron BlueDawn (macOS 13+ Apple Silicon)."
      exit 0
      ;;
  esac
done

die() {
  echo "error: $*" >&2
  exit 1
}

[ "$(uname -s)" = "Darwin" ] || die "this installer is for macOS only (use install.ps1 on Windows)."
[ "$(uname -m)" = "arm64" ] || die "prebuilt macOS packages currently require Apple Silicon (arm64)."

MAC_VER="$(sw_vers -productVersion)"
MAC_MAJOR="$(echo "$MAC_VER" | cut -d. -f1)"
[ "$MAC_MAJOR" -ge 13 ] || die "Zeron BlueDawn requires macOS 13 or later (found $MAC_VER)."

if [ "$FORCE" -ne 1 ] && pgrep -f '/Zeron\.app/Contents/MacOS/' >/dev/null 2>&1; then
  die "Zeron is currently running. Quit Zeron first so active sessions aren't interrupted (or re-run with --force)."
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/zeron-bluedawn.XXXXXX")"
cleanup() {
  rm -rf "$WORK"
}
trap cleanup EXIT

echo "==> Checking latest Zeron BlueDawn release ($FEED_URL)"
curl -fsSL -H "Cache-Control: no-cache" "$FEED_URL/manifest.json" -o "$WORK/manifest.json"
curl -fsSL -H "Cache-Control: no-cache" "$FEED_URL/manifest.json.sig" -o "$WORK/manifest.json.sig"

echo "==> Verifying Ed25519 manifest signature"
KEYGEN="/usr/bin/ssh-keygen"
[ -x "$KEYGEN" ] || KEYGEN="$(command -v ssh-keygen || true)"
[ -n "$KEYGEN" ] || die "ssh-keygen is required to verify the manifest signature."
printf 'zeron-update namespaces="zeron-update" %s\n' "$UPDATE_PUBKEY" > "$WORK/allowed_signers"
"$KEYGEN" -Y verify -f "$WORK/allowed_signers" -I zeron-update -n zeron-update -s "$WORK/manifest.json.sig" < "$WORK/manifest.json" >/dev/null

# Parse version and sha256 using POSIX tools to avoid triggering macOS CLT python3 prompt.
FLAT="$(tr -d '\n\r\t ' < "$WORK/manifest.json")"
VERSION="$(printf '%s' "$FLAT" | sed -n 's/.*"version":"\([0-9][0-9.]*\(-beta\.[0-9][0-9]*\)\{0,1\}\)".*/\1/p')"
[ -n "$VERSION" ] || die "could not parse release version from manifest.json."
ARCHIVE="zeron-${VERSION}-macos-arm64-app.tar.gz"
SHA="$(printf '%s' "$FLAT" | sed -n "s/.*\"${ARCHIVE}\":{\"sha256\":\"\([0-9a-fA-F]\{64\}\)\".*/\1/p" | tr 'A-F' 'a-f')"
[ -n "$SHA" ] || die "manifest.json is missing a valid SHA-256 for $ARCHIVE."

echo "==> Downloading $ARCHIVE"
curl -fsSL "$FEED_URL/$ARCHIVE" -o "$WORK/$ARCHIVE"

ACTUAL_SHA="$(shasum -a 256 "$WORK/$ARCHIVE" | awk '{print $1}' | tr 'A-F' 'a-f')"
[ "$ACTUAL_SHA" = "$SHA" ] || die "SHA-256 mismatch for $ARCHIVE (expected $SHA, got $ACTUAL_SHA)."
echo "    SHA-256 verified: $ACTUAL_SHA"

mkdir -p "$WORK/unpack"
tar -xzf "$WORK/$ARCHIVE" -C "$WORK/unpack"
NEW_APP="$WORK/unpack/Zeron.app"
[ -d "$NEW_APP" ] || die "archive did not contain Zeron.app."
xattr -dr com.apple.quarantine "$NEW_APP" >/dev/null 2>&1 || true

APP_VER="$("$NEW_APP/Contents/MacOS/zeron" --version 2>/dev/null || true)"
[ "$APP_VER" = "zeron $VERSION" ] || die "unexpected binary version '$APP_VER' (expected 'zeron $VERSION')."

DEST_DIR="/Applications"
if [ ! -w "$DEST_DIR" ]; then
  DEST_DIR="$HOME/Applications"
  mkdir -p "$DEST_DIR"
fi
DEST_APP="$DEST_DIR/Zeron.app"
STAGE_APP="$DEST_DIR/.Zeron.app.new-$$"
OLD_APP="$DEST_DIR/.Zeron.app.old-$$"

rm -rf "$STAGE_APP" "$OLD_APP"
ditto "$NEW_APP" "$STAGE_APP"
xattr -dr com.apple.quarantine "$STAGE_APP" >/dev/null 2>&1 || true

if [ -d "$DEST_APP" ]; then
  mv "$DEST_APP" "$OLD_APP"
fi
if ! mv "$STAGE_APP" "$DEST_APP"; then
  [ -d "$OLD_APP" ] && mv "$OLD_APP" "$DEST_APP"
  rm -rf "$STAGE_APP"
  die "failed to install Zeron.app into $DEST_DIR."
fi
rm -rf "$OLD_APP"

echo ""
echo "Installed Zeron BlueDawn v$VERSION -> $DEST_APP"
echo "Auto-update feed: $FEED_URL"
echo "User data preserved: $HOME/Library/Application Support/Zeron"
echo "Note: ad-hoc signed build — macOS may prompt once for Microphone or Keychain access after updates."
