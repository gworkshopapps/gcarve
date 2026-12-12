#!/bin/sh
# Windows, cross-compiled with mingw-w64:
#   sh build.sh x64        Windows 10/11 x64   (x86_64-pc-windows-gnu, stable; on the Mac: brew install mingw-w64)
#   sh build.sh win7-x64   Windows 7/8 x64     (x86_64-win7-windows-gnu, tier 3: nightly + build-std)
#   sh build.sh win7-x86   Windows 7/8 32-bit  (i686-win7-windows-gnu,  tier 3: nightly + build-std)
# The win7 builds run in Docker (docker/Dockerfile.build): Debian's mingw-w64 links msvcrt.dll, which every
# Windows has; Homebrew's links the UCRT, missing on Windows 7/8.1 without update KB2999226.
# -> rust/packaging/out/GCarve-<version>-Windows-<variant>.zip (gcarve.exe, README.txt, run-tests.cmd, samples\)
. "$(dirname "$0")/../env.sh"
# win7 builds load at their fixed address: moved by Windows (ASLR) their thread-local block is not found and the
# program dies at start (0xC0000005) on real Windows; Wine never moves a program, so wine-test can't see it
# (found by the GSketch session on a Windows 11 laptop, 2026-12-10; 0.1.58 and earlier have the flag set).
# The flag is cleared in the finished program (the build image's linker has no --disable-dynamicbase).
NOASLR='import struct,sys;p=sys.argv[1];b=bytearray(open(p,"rb").read());o=struct.unpack_from("<I",b,60)[0]+24+70;v=struct.unpack_from("<H",b,o)[0];struct.pack_into("<H",b,o,v&~0x60);open(p,"wb").write(b)'
VARIANT="${1:-x64}"; EXTRA=""
HERE="$PKG/windows"
case "$VARIANT" in
  x64)      T=x86_64-pc-windows-gnu;  CC=x86_64-w64-mingw32; TC=stable ;;
  win7-x64) T=x86_64-win7-windows-gnu; CC=x86_64-w64-mingw32; TC=nightly ;;
  win7-x86) T=i686-win7-windows-gnu;  CC=i686-w64-mingw32;   TC=nightly; EXTRA="-C panic=abort" ;;  # mingw i686 unwinding (SJLJ) is not what Rust expects
  *) echo "usage: $0 x64|win7-x64|win7-x86"; exit 2 ;;
esac
[ $TC = nightly ] && in_docker "$@"
command -v $CC-gcc >/dev/null || { echo "needs mingw-w64: brew install mingw-w64"; exit 1; }
cd "$RUST"

# icon + version resource, linked straight into the exe (no build.rs change needed)
OBJ="$OUT/obj-$VARIANT"; mkdir -p "$OBJ"
V4="$(echo "$VERSION" | tr . ,),0"
sed -e "s#@ICON@#$REPO/app/branding/appicon.ico#" -e "s/@V4@/$V4/g" -e "s/@VERSION@/$VERSION/g" "$HERE/gcarve.rc.in" > "$OBJ/gcarve.rc"
$CC-windres "$OBJ/gcarve.rc" -O coff -o "$OBJ/gcarve-res.o"

TUP="$(echo $T | tr a-z- A-Z_)"
export CARGO_TARGET_${TUP}_LINKER=$CC-gcc
# GUI subsystem (no console window); the resource object carries icon + version info
# no build-machine paths in the exe (generated bindings embed their OUT_DIR)
export CARGO_TARGET_${TUP}_RUSTFLAGS="-C link-arg=-Wl,--subsystem,windows -C link-arg=$OBJ/gcarve-res.o --remap-path-prefix=$HOME=/home --remap-path-prefix=$REPO=/gcarve $EXTRA"
export CC_$(echo $T | tr - _)=$CC-gcc
if [ $TC = nightly ]; then
  rustup component add rust-src --toolchain nightly >/dev/null
  cargo +nightly build -p gcarve-app --profile dist $FEATURES --target $T -Zbuild-std=std,panic_abort
else
  rustup target add $T >/dev/null
  cargo build -p gcarve-app --profile dist $FEATURES --target $T
fi

EXE="$TARGET_DIR/$T/dist/gcarve.exe"
NAME="GCarve-$VERSION-Windows-$VARIANT"
STAGE="$OUT/$NAME"; rm -rf "$STAGE" "$STAGE.zip"; mkdir -p "$STAGE/samples"
cp "$EXE" "$STAGE/gcarve.exe"
case $VARIANT in win7-*)  # combase.dll -> ole32.dll, then fail if any Windows 8+ DLL is still imported
  python3 "$HERE/imports.py" "$STAGE/gcarve.exe" --fix-combase > "$OBJ/imports.txt" || { cat "$OBJ/imports.txt"; exit 1; }
  tail -1 "$OBJ/imports.txt"
  python3 -I -c "$NOASLR" "$STAGE/gcarve.exe"  # DYNAMIC_BASE and HIGH_ENTROPY_VA off
  python3 -I -c "import struct,sys;b=open(sys.argv[1],'rb').read();o=struct.unpack_from('<I',b,60)[0]+24;sys.exit(struct.unpack_from('<H',b,o+70)[0]&0x40)" "$STAGE/gcarve.exe" || { echo "win7 build has ASLR on: it won't start on real Windows"; exit 1; } ;;
esac
cp "$HERE/run-tests.cmd" "$STAGE/"
sed "s/@VARIANT@/$VARIANT/" "$HERE/README.txt" > "$STAGE/README.txt"
cp "$REPO/samples/showcase.tlp" "$REPO/samples/demo.dxf" "$REPO/samples/demo.svg" "$REPO/samples/pyramid.stl" "$STAGE/samples/"
# software drawing for PCs / VMs without OpenGL 2 (gcarve.exe restarts on it when the driver's GL fails, gcarve-ui
# softgl.rs; inbox #302): Mesa's llvmpipe / softpipe, in software\ so it's only loaded on purpose (beside gcarve.exe
# it would replace the PC's own GPU OpenGL). MIT; pinned and checksummed, cached outside git. Its x64 build needs the
# UCRT (Windows 10+), so the x64 zip only; the win7 READMEs say what to do instead.
if [ "$VARIANT" = x64 ]; then
  MV=26.3.1; MSUM=c7d8c39f43a248a06debb5523d39facb58d0e029e0334ed49bfd23273e4809cf
  MC="$HERE/.mesa-$MV"; MZ="$MC/mesa3d-$MV-release-mingw.7z"
  if [ ! -f "$MC/x64/libgallium_wgl.dll" ]; then
    mkdir -p "$MC"
    [ -f "$MZ" ] || curl -fsSL -o "$MZ" "https://github.com/pal1000/mesa-dist-win/releases/download/$MV/mesa3d-$MV-release-mingw.7z" || { rm -f "$MZ"; echo "Mesa download failed"; exit 1; }
    echo "$MSUM  $MZ" | shasum -a 256 -c - >/dev/null || { rm -f "$MZ"; echo "Mesa download checksum mismatch"; exit 1; }
    bsdtar -xf "$MZ" -C "$MC" x64/opengl32.dll x64/libgallium_wgl.dll
  fi
  mkdir -p "$STAGE/software"
  cp "$MC/x64/opengl32.dll" "$MC/x64/libgallium_wgl.dll" "$STAGE/software/"
  sed 's/$/\r/' "$HERE/LICENSE-Mesa.txt" > "$STAGE/software/LICENSE.txt"  # Mesa's and LLVM's notices travel with the DLLs
  sed -i '' '/^Needs OpenGL 2.0/,/^$/c\
Needs OpenGL 2.0 or newer (any graphics driver from the last ~15 years). Without it (no graphics\
driver, Remote Desktop, a virtual machine) GCarve starts again by itself on the software renderer\
in software\\ (Mesa, slower but complete). Keep that folder next to gcarve.exe.\

' "$STAGE/README.txt"
fi
# CRLF for the Windows text files
for f in "$STAGE/run-tests.cmd" "$STAGE/README.txt"; do sed 's/$/\r/' "$f" > "$f.tmp" && mv "$f.tmp" "$f"; done
(cd "$OUT" && zip -qr "$NAME.zip" "$NAME")
ls -l "$STAGE/gcarve.exe" "$STAGE.zip"
