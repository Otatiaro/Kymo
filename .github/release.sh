#!/usr/bin/env bash
# One platform's part of a release (.github/workflows/release.yml), in two
# steps, between which the Windows job signs the executables:
#
#   build  gives kymo and kymo-ui the release's version, tests the host,
#          builds them and checks the version they say;
#   pack   packs them with the README, the licence and the JSON schemas
#          into dist/; on Linux, the Debian package too (deb.sh).
#
#   release.sh build|pack <platform name> <executable suffix> <version>
set -euo pipefail
step=$1
platform=$2
exe=$3
version=$4

build() {
  # The workspace's version, 0.0.0 in the repository: the release's, in the
  # manifest and in the lock, which --locked holds to the manifest.
  sed -i "/^\[workspace\.package\]/,/^\[/s/^version = \".*\"/version = \"$version\"/" host/Cargo.toml
  sed -i -E "/^name = \"kymo(-ui)?\"\r?$/{n;s/^version = \"[^\"]*\"/version = \"$version\"/}" host/Cargo.lock
  [ "$(sed -n -E "/^name = \"kymo(-ui)?\"\r?$/{n;p}" host/Cargo.lock | grep -c "^version = \"$version\"")" -eq 2 ]
  grep -q "^version = \"$version\"" host/Cargo.toml

  cargo test --release --locked --manifest-path host/Cargo.toml -p kymo -p kymo-ui
  cargo build --release --locked --manifest-path host/Cargo.toml -p kymo -p kymo-ui

  local said
  said=$("host/target/release/kymo$exe" --version)
  case $said in
    *"$version"*) echo "$said" ;;
    *) echo "kymo --version says \"$said\", not $version" >&2; exit 1 ;;
  esac
}

pack() {
  local name="kymo-v$version-$platform"
  mkdir -p "dist/$name/schema"
  cp "host/target/release/kymo$exe" "host/target/release/kymo-ui$exe" README.md LICENSE "dist/$name/"
  cp host/schema/*.json "dist/$name/schema/"
  (
    cd dist
    if [ -n "$exe" ]; then
      7z a -tzip "$name.zip" "$name" > /dev/null
    else
      tar czf "$name.tar.gz" "$name"
    fi
    rm -r "$name"
  )

  case $platform in
    linux-*) .github/deb.sh "$version" ;;
  esac
}

case $step in
  build) build ;;
  pack) pack ;;
  *) echo "release.sh: build or pack, not \"$step\"" >&2; exit 1 ;;
esac
