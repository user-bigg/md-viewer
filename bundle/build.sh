#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR=target
app="target/MD Viewer.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

cargo build --release --bin mdv
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/mdv "$app/Contents/MacOS/mdv"
cp bundle/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
sed "s/VERSION/$version/" bundle/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app"
echo "$app"
