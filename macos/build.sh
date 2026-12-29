#!/bin/sh
set -eu
cd "$(dirname "$0")"
app=".build/C6 Studio.app"
bin="$app/Contents/MacOS"
mkdir -p "$bin"
export TMPDIR="$PWD/.build"
cargo build --locked --release --features desktop --manifest-path ../sender/Cargo.toml
cp ../sender/target/release/c6-ui "$bin/C6Studio"
cp Info.plist "$app/Contents/"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
open "$app"
