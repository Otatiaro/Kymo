#!/usr/bin/env bash
# The Debian package of a release, for the machine's architecture, from the
# host built by release.sh: kymo and kymo-ui in /usr/bin, the menu entry,
# the MIME type of a capture and the icons the Linux kymo-ui --register
# writes for a user (host/assets), the probes' udev rules, which let a user
# of a desktop seat or of the plugdev group open a probe with no sudo, the
# JSON schemas, the README and the licences. Its dependencies are the
# libraries the binaries link (dpkg-shlibdeps); the graphics kymo-ui loads
# at run time are recommended.
#
#   deb.sh <version>
set -euo pipefail
version=$1
arch=$(dpkg --print-architecture)
assets=host/assets
work=$(mktemp -d)
root=$work/root
trap 'rm -rf "$work"' EXIT

install -Dm755 host/target/release/kymo "$root/usr/bin/kymo"
install -Dm755 host/target/release/kymo-ui "$root/usr/bin/kymo-ui"
install -Dm644 "$assets/kymo-ui.desktop" "$root/usr/share/applications/kymo-ui.desktop"
install -Dm644 "$assets/kymo.xml" "$root/usr/share/mime/packages/kymo.xml"
for png in "$assets"/icons/*.png; do
  size=$(basename "$png" .png)
  install -Dm644 "$png" "$root/usr/share/icons/hicolor/${size}x$size/apps/kymo-ui.png"
  install -Dm644 "$png" "$root/usr/share/icons/hicolor/${size}x$size/mimetypes/application-x-kymo-capture.png"
done
install -Dm644 "$assets/kymo.svg" "$root/usr/share/icons/hicolor/scalable/apps/kymo-ui.svg"
install -Dm644 "$assets/kymo.svg" "$root/usr/share/icons/hicolor/scalable/mimetypes/application-x-kymo-capture.svg"
install -Dm644 "$assets/69-kymo-probes.rules" "$root/usr/lib/udev/rules.d/69-kymo-probes.rules"
for schema in host/schema/*.json; do
  install -Dm644 "$schema" "$root/usr/share/kymo/schema/$(basename "$schema")"
done
install -Dm644 README.md "$root/usr/share/doc/kymo/README.md"

{
  cat << 'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Kymo
Source: https://github.com/Otatiaro/Kymo

Files: *
EOF
  echo "Copyright: $(sed -n 's/^Copyright (c) //p' LICENSE)"
  echo "License: MIT"
  sed -e 's/^$/./' -e 's/^/ /' LICENSE
  cat << 'EOF'

Files: usr/lib/udev/rules.d/69-kymo-probes.rules
Copyright: the probe-rs project, from the udev rules of the OpenOCD project
License: GPL-2.0
 The probe-rs udev rules (https://probe.rs/files/69-probe-rs.rules),
 unchanged. On Debian systems, the full text of the GNU General Public
 License version 2 is in /usr/share/common-licenses/GPL-2.
EOF
} > "$work/copyright"
install -Dm644 "$work/copyright" "$root/usr/share/doc/kymo/copyright"

# The libraries the binaries link: dpkg-shlibdeps reads debian/control.
mkdir -p "$work/debian"
printf 'Source: kymo\n\nPackage: kymo\nArchitecture: any\n' > "$work/debian/control"
depends=$(cd "$work" && dpkg-shlibdeps -O -e root/usr/bin/kymo -e root/usr/bin/kymo-ui)
depends=${depends#shlibs:Depends=}

mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" << EOF
Package: kymo
Version: $version
Architecture: $arch
Maintainer: Otatiaro <47244120+Otatiaro@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Recommends: libvulkan1 | libegl1, libxkbcommon-x11-0
Section: devel
Priority: optional
Homepage: https://github.com/Otatiaro/Kymo
Description: event tracer for Cortex-M targets, host side
 kymo records the trace ring of a Cortex-M target through a debug probe
 (probe-rs, J-Link, ST-Link) and reads its captures: events, statistics,
 rules for CI. kymo-ui shows a capture on a timeline.
EOF

# The probes' rules applied to a probe already plugged in.
for script in postinst postrm; do
  cat > "$root/DEBIAN/$script" << 'EOF'
#!/bin/sh
set -e
if command -v udevadm > /dev/null 2>&1; then
  udevadm control --reload-rules 2> /dev/null || true
  udevadm trigger --subsystem-match=usb --action=change 2> /dev/null || true
fi
EOF
  chmod 755 "$root/DEBIAN/$script"
done

mkdir -p dist
dpkg-deb --build --root-owner-group "$root" "dist/kymo_${version}_$arch.deb"
dpkg-deb --info "dist/kymo_${version}_$arch.deb"
