#!/bin/sh
# Installs the .deb with apt in a clean system (Docker), opens the showcase headless, then removes it again.
# test-deb.sh [aarch64|x86_64] [image, default debian:bookworm-slim]
. "$(dirname "$0")/../env.sh"
A="${1:-aarch64}"; I="${2:-debian:bookworm-slim}"
[ "$A" = x86_64 ] && P=linux/amd64 || P=linux/arm64
SHOT="shot-deb-$A-$(echo "$I" | tr ':/' '--').png"; rm -f "$OUT/$SHOT"
docker run --rm --platform $P -v "$OUT:/out" -e DEBIAN_FRONTEND=noninteractive "$I" sh -ec "
  apt-get update -qq
  cp /out/GCarve-$VERSION-Linux-$A.deb /tmp/g.deb && chmod 644 /tmp/g.deb
  apt-get install -y -qq --no-install-recommends /tmp/g.deb >/dev/null
  apt-get install -y -qq --no-install-recommends xvfb xauth libgl1-mesa-dri >/dev/null
  gcarve posts | tail -1
  GCARVE_SHOT=/out/$SHOT LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -s '-screen 0 1400x900x24' gcarve /usr/share/gcarve/samples/showcase.tlp
  apt-get remove -y -qq gcarve >/dev/null
  test ! -e /usr/bin/gcarve && test ! -e /usr/share/gcarve"
test -s "$OUT/$SHOT" && echo "PASS deb $A on $I" || { echo "FAIL deb $A on $I"; exit 1; }
