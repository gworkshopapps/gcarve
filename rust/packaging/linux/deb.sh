#!/bin/sh
# The Linux builds as Debian / Ubuntu / Mint packages, from the .tar.gz files build.sh made (run that first):
# -> rust/packaging/out/GCarve-<version>-Linux-<arch>.deb. Test: linux/test-deb.sh
. "$(dirname "$0")/../env.sh"
in_docker "$@"
for A in aarch64 x86_64; do
  [ $A = aarch64 ] && DEB=arm64 || DEB=amd64
  NAME="GCarve-$VERSION-Linux-$A"
  # staged outside the mounted folder: file modes survive there
  T="$(mktemp -d)"; R="$T/root"
  tar -C "$T" -xzf "$OUT/$NAME.tar.gz"
  install -D -m755 "$T/$NAME/gcarve" "$R/usr/bin/gcarve"
  install -D -m644 "$REPO/app/branding/gcarve.desktop" "$R/usr/share/applications/gcarve.desktop"
  install -D -m644 "$REPO/app/branding/gcarve.xml" "$R/usr/share/mime/packages/gcarve.xml"
  install -D -m644 "$REPO/app/branding/appicon-512.png" "$R/usr/share/icons/hicolor/512x512/apps/gcarve.png"
  install -D -m644 "$REPO/release-repo/LICENSE" "$R/usr/share/doc/gcarve/copyright"
  for f in "$T/$NAME"/samples/*; do install -D -m644 "$f" "$R/usr/share/gcarve/samples/$(basename "$f")"; done
  mkdir -p "$R/DEBIAN"
  # the window libraries are opened at run time, so nothing but this list asks for them
  cat > "$R/DEBIAN/control" <<C
Package: gcarve
Version: $VERSION
Architecture: $DEB
Maintainer: G Workshop <support@gcarve.app>
Installed-Size: $(du -sk "$R/usr" | cut -f1)
Depends: libc6 (>= 2.31), libgcc-s1, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2
Recommends: libgl1-mesa-dri, libwayland-client0, xdg-desktop-portal, xdg-utils
Section: graphics
Priority: optional
Homepage: https://gcarve.app
Description: CNC design, toolpath and G-code software
 Draw or import vectors, make toolpaths, simulate the cut and export G-code
 for CNC routers.
C
  chmod -R go-w "$R"
  dpkg-deb --root-owner-group -Zxz --build "$R" "$OUT/$NAME.deb"
  rm -rf "$T"
  ls -l "$OUT/$NAME.deb"
done
