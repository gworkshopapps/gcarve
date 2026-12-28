#!/bin/sh
# appicon.icns from appicon.svg: on the Mac the rounded square fills 824 of 1024 (Apple's grid, app standard section 7);
# the SVG itself, the .ico and the PNGs keep 902 for Windows, Linux and the web. Needs Google Chrome.
set -e
cd "$(dirname "$0")"; T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT; mkdir "$T/appicon.iconset"
sed -e 's#</defs>#</defs><g transform="translate(512 512) scale(.91353) translate(-512 -512)">#' -e 's#</svg>#</g></svg>#' appicon.svg > "$T/mac.svg"
"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless --disable-gpu --user-data-dir="$T/chrome" \
  --default-background-color=00000000 --window-size=1024,1024 --screenshot="$T/1024.png" "file://$T/mac.svg" 2>/dev/null
for s in 16 32 128 256 512; do
  sips -z $s $s "$T/1024.png" --out "$T/appicon.iconset/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) "$T/1024.png" --out "$T/appicon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns -o appicon.icns "$T/appicon.iconset"
