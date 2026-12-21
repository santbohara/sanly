#!/usr/bin/env bash
# Packs a built, statically linked binary into an AppImage.
#
#   packaging/linux/appimage.sh path/to/sanly path/to/output.AppImage
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 BINARY OUTPUT" >&2
  exit 2
fi
binary=$1
output=$2

# Fixed versions with their checksums, so every build uses the same tools.
tool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
runtime_url=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch() {
  curl --fail --silent --show-error --location --retry 3 --output "$2" "$1"
  echo "$3  $2" | sha256sum --check --quiet -
}
fetch "$tool_url" "$work/appimagetool" "$tool_sha"
fetch "$runtime_url" "$work/runtime" "$runtime_sha"
chmod +x "$work/appimagetool"

app="$work/Sanly.AppDir"
install -Dm755 "$binary" "$app/usr/bin/sanly"
install -Dm644 "$root/packaging/linux/sanly.desktop" "$app/usr/share/applications/sanly.desktop"
install -Dm644 "$root/assets/icons/sanly-256.png" "$app/usr/share/icons/hicolor/256x256/apps/sanly.png"
cp "$root/packaging/linux/sanly.desktop" "$app/sanly.desktop"
cp "$root/assets/icons/sanly-256.png" "$app/sanly.png"
ln -s sanly.png "$app/.DirIcon"
ln -s usr/bin/sanly "$app/AppRun"

# Extracting instead of mounting works where FUSE is missing, as on CI.
ARCH=x86_64 "$work/appimagetool" --appimage-extract-and-run \
  --runtime-file "$work/runtime" --no-appstream "$app" "$output"
