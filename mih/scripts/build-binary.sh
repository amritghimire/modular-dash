#!/usr/bin/env bash
# Build the standalone `mih` binary for the host platform, archive it, and emit a
# checksum. The release contract (binary name, archive layout, checksums) lives here
# so the same steps run locally and in CI.
#
#   scripts/build-binary.sh            # build for the host platform
#   MIH_PLATFORM=linux-x64 scripts/build-binary.sh   # override the platform label
#
# PyInstaller cannot cross-compile: run this on each target OS (or in a
# platform-matched container, e.g. python:3.12-slim-bookworm for the glibc Docker target).
set -euo pipefail
cd "$(dirname "$0")/.."

# Derive a platform label (goos-goarch style) unless one is supplied.
if [ -z "${MIH_PLATFORM:-}" ]; then
  os="$(uname -s)"; arch="$(uname -m)"
  case "$os" in
    Linux)  goos=linux ;;
    Darwin) goos=darwin ;;
    MINGW*|MSYS*|CYGWIN*) goos=windows ;;
    *) goos="$(echo "$os" | tr '[:upper:]' '[:lower:]')" ;;
  esac
  case "$arch" in
    x86_64|amd64) goarch=x64 ;;
    arm64|aarch64) goarch=arm64 ;;
    *) goarch="$arch" ;;
  esac
  MIH_PLATFORM="$goos-$goarch"
fi

bin=mih
case "$MIH_PLATFORM" in windows-*) bin=mih.exe ;; esac

echo "==> Building mih binary for $MIH_PLATFORM"
rm -rf build "dist/$bin" "dist/mih" "dist/mih.exe"
pyinstaller --noconfirm --clean mih.spec

test -f "dist/mih/$bin" || { echo "build failed: dist/mih/$bin not produced" >&2; exit 1; }
chmod +x "dist/mih/$bin"

# Smoke test: the binary must load its bundled harness data (no Python on PATH assumed
# for the run itself, but demo mode avoids any network).
echo "==> Smoke test (demo mode)"
MIH_PROVIDER_MODE=demo "dist/mih/$bin" prepare eod >/dev/null
"dist/mih/$bin" --version

echo "==> Packaging archive"
case "$MIH_PLATFORM" in
  windows-*)
    archive="mih-$MIH_PLATFORM.zip"
    ( cd dist && zip -qr "$archive" mih )
    ;;
  *)
    archive="mih-$MIH_PLATFORM.tar.gz"
    tar -czf "dist/$archive" -C dist mih
    ;;
esac

# One platform is built per invocation; write a fresh checksum file for this run
# (CI collects per-platform artifacts separately).
( cd dist && { command -v sha256sum >/dev/null && sha256sum "$archive" || shasum -a 256 "$archive"; } >SHA256SUMS.txt )
echo "==> Done: dist/$archive"
cat dist/SHA256SUMS.txt
