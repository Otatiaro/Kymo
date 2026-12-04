#!/usr/bin/env bash
# One platform's part of a release (.github/workflows/release.yml): checks
# that the tag is the host's version, tests the host, builds kymo and
# kymo-ui, and packs them with the README, the licence and the JSON schemas
# into dist/; on Linux, with kymo-ui's menu entry and icons too.
#
#   release.sh <platform name> <executable suffix>
set -euo pipefail
platform=$1
exe=$2

# The version of kymo and kymo-ui, the workspace's (host/Cargo.toml).
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' host/Cargo.toml)
if [ "v$version" != "$GITHUB_REF_NAME" ]; then
  echo "tag $GITHUB_REF_NAME, host/Cargo.toml's workspace at $version" >&2
  exit 1
fi

cargo test --release --locked --manifest-path host/Cargo.toml -p kymo -p kymo-ui
cargo build --release --locked --manifest-path host/Cargo.toml -p kymo -p kymo-ui

name="kymo-$GITHUB_REF_NAME-$platform"
mkdir -p "dist/$name/schema"
cp "host/target/release/kymo$exe" "host/target/release/kymo-ui$exe" README.md LICENSE "dist/$name/"
cp host/schema/*.json "dist/$name/schema/"
# On Linux, kymo-ui's menu entry and icons, laid out as ~/.local/share or
# /usr/share takes them (the README says how).
if [ -z "$exe" ]; then
  share="dist/$name/share"
  mkdir -p "$share/applications" "$share/icons/hicolor/scalable/apps"
  cp host/ui/assets/kymo-ui.desktop "$share/applications/"
  cp host/ui/assets/kymo.svg "$share/icons/hicolor/scalable/apps/kymo-ui.svg"
  for png in host/ui/assets/icons/*.png; do
    size=$(basename "$png" .png)
    mkdir -p "$share/icons/hicolor/${size}x${size}/apps"
    cp "$png" "$share/icons/hicolor/${size}x${size}/apps/kymo-ui.png"
  done
fi
cd dist
if [ -n "$exe" ]; then
  7z a -tzip "$name.zip" "$name" > /dev/null
else
  tar czf "$name.tar.gz" "$name"
fi
rm -r "$name"
