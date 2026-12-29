#!/bin/sh
set -eu
cd "$(dirname "$0")"
app=".build/C6 Studio.app"
bin="$app/Contents/MacOS"
mkdir -p "$bin" "$app/Contents/Resources"
export TMPDIR="$PWD/.build"
cargo build --locked --release --features desktop --manifest-path ../sender/Cargo.toml
cp ../sender/target/release/c6-ui "$bin/C6Studio"
cp Info.plist "$app/Contents/"
cp C6Studio.icns "$app/Contents/Resources/"
package=$(cargo pkgid --locked --manifest-path ../sender/Cargo.toml -p c6-ui)
plutil -replace CFBundleShortVersionString -string "${package##*@}" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "${package##*@}" "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [ "${GITHUB_ACTIONS:-}" != true ]; then
    open "$app"
fi
