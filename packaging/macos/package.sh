#!/usr/bin/env bash
# Universal binary -> command line tar.gz and netdrift.app zip.
# Usage: packaging/macos/package.sh <version> <output dir>
set -euo pipefail
version=$1
out=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

dir="netdrift-$version-macos-universal"
mkdir "$work/$dir"
lipo -create -output "$work/$dir/netdrift" \
    target/aarch64-apple-darwin/release/netdrift \
    target/x86_64-apple-darwin/release/netdrift
# Ad-hoc signature: required to run on Apple Silicon, not a developer identity.
codesign --force --sign - "$work/$dir/netdrift"
cp README.md CHANGELOG.md LICENSE "$work/$dir/"
tar czf "$out/$dir.tar.gz" -C "$work" "$dir"

app="$work/netdrift.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$work/$dir/netdrift" "$app/Contents/MacOS/"
cp assets/icon/netdrift.icns LICENSE "$app/Contents/Resources/"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" "$out/netdrift-$version-macos-app.zip"
ls -l "$out"
