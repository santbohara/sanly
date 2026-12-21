#!/usr/bin/env bash
# Builds the .deb, .rpm, AppImage and .tar.gz into dist/ from the already built
# static binary, installing the two packaging tools if they are missing.
# CI runs it on every push and the release on every tag.
#
#   packaging/linux/package.sh VERSION
set -euo pipefail

version=${1:?usage: $0 VERSION}
target=x86_64-unknown-linux-musl
binary="target/$target/release/sanly"
name="sanly-$version-linux-x86_64"

command -v cargo-deb >/dev/null || cargo install cargo-deb --version 3.8.0 --locked
command -v cargo-generate-rpm >/dev/null || cargo install cargo-generate-rpm --version 0.21.1 --locked

mkdir -p dist
cargo deb --no-build --no-strip --target "$target" --output "dist/$name.deb"
cargo generate-rpm --target "$target" --auto-req disabled --output "dist/$name.rpm"
bash packaging/linux/appimage.sh "$binary" "dist/$name.AppImage"

folder="sanly-$version"
mkdir -p "package/$folder"
cp "$binary" packaging/linux/sanly.desktop assets/logo.svg \
  assets/icons/sanly-256.png LICENSE README.md "package/$folder/"
tar -C package -czf "dist/$name.tar.gz" "$folder"

# The packages must at least hold the program, and the AppImage must start.
dpkg-deb --contents "dist/$name.deb" | grep -q 'usr/bin/sanly'
"dist/$name.AppImage" --appimage-extract-and-run --version
