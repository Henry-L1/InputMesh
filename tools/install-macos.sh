#!/bin/bash
# Installs InputMesh from an archive that was downloaded from the release
# page.
#
# A program that is downloaded with a browser carries the quarantine
# attribute. macOS then refuses to start it, because the program is not
# signed with a developer certificate and not notarized by Apple. The
# attribute is removed here, the program is copied into the applications
# folder and started.
#
# Usage:
#   ./tools/install-macos.sh [path/to/InputMesh-vX.Y.Z-macos-arm64.app.zip]

set -euo pipefail

archive="${1:-}"
if [ -z "$archive" ]; then
  archive="$(find "$HOME/Downloads" -maxdepth 1 -name 'InputMesh-v*-macos-*.app.zip' \
    -print -quit 2>/dev/null || true)"
fi

if [ -z "$archive" ] || [ ! -f "$archive" ]; then
  echo "usage: $0 [path/to/InputMesh-vX.Y.Z-macos-arm64.app.zip]" >&2
  exit 2
fi

echo "installing $archive"
xattr -dr com.apple.quarantine "$archive"

workdir="$(mktemp -d)"
trap 'rm -rf "$workdir"' EXIT
ditto -x -k "$archive" "$workdir"

app="$(find "$workdir" -maxdepth 2 -name 'InputMesh.app' -print -quit)"
if [ -z "$app" ]; then
  echo "the archive does not contain InputMesh.app" >&2
  exit 1
fi

xattr -dr com.apple.quarantine "$app"
rm -rf /Applications/InputMesh.app
cp -R "$app" /Applications/
open /Applications/InputMesh.app
echo "InputMesh was installed into /Applications and started"
