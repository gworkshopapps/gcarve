#!/bin/sh
# The Windows setup program, from the three zips build.sh made (x64, win7-x64, win7-x86):
#   sh installer.sh  ->  rust/packaging/out/GCarve-<version>-Windows-setup.exe   (needs NSIS: brew install makensis)
# What it does on the PC: see installer.nsi.
# Release: GCARVE_RELEASE=1 sh installer.sh  signs the three gcarve.exe (the zips are made again with them), then the
# setup program; stops when signing fails. Never for test builds: signatures are paid for. SHA256SUMS.txt comes after.
. "$(dirname "$0")/../env.sh"
command -v makensis >/dev/null || { echo "needs NSIS: brew install makensis"; exit 1; }
SRC="$OUT/setup-src"; rm -rf "$SRC"; mkdir -p "$SRC"
for V in x64 win7-x64 win7-x86; do
  Z="$OUT/GCarve-$VERSION-Windows-$V.zip"
  [ -f "$Z" ] || { echo "missing $Z (sh build.sh $V)"; exit 1; }
  unzip -q "$Z" -d "$SRC"
done
sign() { [ "${GCARVE_RELEASE:-}" = 1 ] || return 0; sh "${GCARVE_SIGN_WINDOWS:-$REPO/../gworkshop/tools/signing/sign-windows.sh}" "$@"; }
sign "$SRC"/*/gcarve.exe
if [ "${GCARVE_RELEASE:-}" = 1 ]; then
  for V in x64 win7-x64 win7-x86; do
    N="GCarve-$VERSION-Windows-$V"
    (cd "$SRC" && rm -f "$OUT/$N.zip" && zip -qr "$OUT/$N.zip" "$N")
  done
fi
SETUP="$OUT/GCarve-$VERSION-Windows-setup.exe"
makensis -V2 -DVERSION="$VERSION" -DSRC="$SRC" -DICON="$REPO/app/branding/appicon.ico" -DOUTFILE="$SETUP" "$PKG/windows/installer.nsi"
sign "$SETUP"
rm -rf "$SRC"
ls -l "$SETUP"
