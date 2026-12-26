# Rust GCarve packaging

One script per target; artifacts land in `rust/packaging/out/` (gitignored). A release uploads the nine packages and
`SHA256SUMS.txt` to the public GitHub releases; anything else stays local. Release profile for packages = `[profile.dist]` in
`rust/Cargo.toml` (release + fat LTO, 1 codegen unit, stripped; opt-level stays 3 so CAM speed is unchanged).
Packages keep the `screenshot` feature (inactive unless `GCARVE_SHOT` is set): the self-checks use it.

| Target | Command | Runs on | Output |
|---|---|---|---|
| macOS universal | `sh rust/packaging/macos/build.sh` (test: `macos/test.sh`) | Mac | `GCarve.app`, `GCarve-<v>-macOS.dmg` |
| Windows 10/11 x64 | `sh rust/packaging/windows/build.sh x64` | Mac, `brew install mingw-w64` | `GCarve-<v>-Windows-x64.zip` |
| Windows 7/8 x64 | `sh rust/packaging/windows/build.sh win7-x64` | Docker (auto) | `GCarve-<v>-Windows-win7-x64.zip` |
| Windows 7/8 32-bit | `sh rust/packaging/windows/build.sh win7-x86` | Docker (auto) | `GCarve-<v>-Windows-win7-x86.zip` |
| Windows installer (7 to 11) | `sh rust/packaging/windows/installer.sh`, after the three zips; release: `GCARVE_RELEASE=1` signs the programs, remakes the zips and signs the setup | Mac, `brew install makensis` | `GCarve-<v>-Windows-setup.exe` |
| Linux x86_64 + arm64 | `sh rust/packaging/linux/build.sh` (test: `linux/test.sh [aarch64\|x86_64]`) | Docker (auto) | `GCarve-<v>-Linux-<arch>.tar.gz` |
| Debian / Ubuntu / Mint x86_64 + arm64 | `sh rust/packaging/linux/deb.sh`, after the Linux build (test: `linux/test-deb.sh [aarch64\|x86_64] [image]`) | Docker (auto) | `GCarve-<v>-Linux-<arch>.deb` |

Docker = Colima. The build image `gcarve-rust-build` (`docker/Dockerfile.build`, Debian 11 from
archive.debian.org) has rustup stable + nightly, the x86_64 Linux cross gcc and Debian's mingw-w64.
Caches (mine, safe to delete): `rust/target/docker/`, Docker volume `gcarve-rust-registry`, image
`gcarve-rust-build`; Mac builds use `rust/target/<triple>/dist`.

## Details per target
- **macOS**: arm64 slice min 11.0, x86_64 slice min 10.13 (`LC_VERSION_MIN_MACOSX 10.13`); `lipo` universal;
  Info.plist = `rust/packaging/macos/Info.plist.in` (registers `.tlp`, docicon) with LSMinimumSystemVersion 10.13; signed ad-hoc,
  or `GCARVE_CODESIGN_IDENTITY="GCarve Dev"`; release: `GCARVE_RELEASE=1` signs with the Developer ID, then `macos/notarize.sh`; `.dmg` via hdiutil (with an /Applications link).
  Install window picture = `macos/dmg/background.tiff`, from the hub's kit (`gworkshop/apps-standard/dmg/backgrounds/gcarve.tiff`, new arrow
  2026-12-22, first used in 0.1.80). Open the finished DMG once and look at it before it goes out.
- **Windows signing** (since 0.1.81; rules: `gworkshop/apps-standard/STANDARD.md` §8): test on the PC with
  the signed files, `Get-AuthenticodeSignature` must say Valid for the setup and all three programs; no unsigned release.
  NSIS's own `uninstall.exe` is not signed. Not tried: signed programs on a real Windows 7 / 8 or 32-bit PC (none here).
- **Windows**: icon (`app/branding/appicon.ico`) + VERSIONINFO from `windows/gcarve.rc.in` (windres object
  passed as a link arg, no build.rs change); GUI subsystem via `-Wl,--subsystem,windows`. Zip = gcarve.exe,
  README.txt, run-tests.cmd, samples\ (libgcc linked statically). The x64 zip also has software\ = Mesa's software OpenGL,
  used by itself when the PC has no working driver (needs the UCRT, so not in the win7 zips).
  - x64 (Win10/11): stable `x86_64-pc-windows-gnu`, Homebrew mingw (UCRT; built into Windows 10).
  - Win7/8: tier-3 `x86_64-win7-windows-gnu` / `i686-win7-windows-gnu`, nightly `-Zbuild-std`, Debian mingw
    (msvcrt.dll, present on every Windows; Homebrew's mingw would need the UCRT update KB2999226).
    Found and fixed: `windows-core` 0.62 imports `CoTaskMemFree`/`CoCreateFreeThreadedMarshaler` from
    **combase.dll (Windows 8+)** → the exe would not start on Windows 7. `windows/imports.py --fix-combase`
    renames that import to ole32.dll (Windows 7's ole32 exports both; on 8+ ole32 forwards to combase) and then
    fails the build if any Windows 8+ DLL is still imported. The remaining kernel32/user32 import list was checked
    by eye against Win7 (no WaitOnAddress, GetSystemTimePreciseAsFileTime, *ForDpi, …: winit loads those dynamically).
    32-bit uses `-C panic=abort` (mingw i686 unwinding is SJLJ, Rust wants DWARF): a panic exits instead of unwinding.
    getrandom/std pick RtlGenRandom (SystemFunction036) on the win7 targets.
  - `windows/run-tests.cmd` (in every zip): starts gcarve.exe with samples\showcase.tlp, screenshot after 20 frames,
    writes test-results.txt + test-shot.png. OpenGL 2+ needed; README.txt says how to use Mesa's opengl32.dll
    on PCs/VMs without a GL driver.
- **Linux**: built on Debian 11 → max symbol GLIBC_2.30 (runs on Debian 11+, Ubuntu 20.04+, RHEL 9+). tar.gz with
  gcarve, gcarve.desktop, gcarve.png, install.sh (~/.local). X11/Wayland/GL libs are dlopened from the system
  (needs libGL/libEGL, libxkbcommon-x11 or wayland); file dialogs need an xdg-desktop-portal. No AppImage
  (it would bundle nothing useful: the GL/X libs must come from the system anyway).

Build caches (`rust/target/<triple>`, `rust/target/docker`, `out/obj-*`, the `gcarve-wine` Colima profile and its disk
`~/.colima/_lima/_disks/colima-gcarve-wine`) are safe to delete; the scripts recreate them.

## Sizes (0.1.77)
macOS dmg 35 MB · Windows setup 58 MB · x64 zip 46 MB (Mesa is about 29 of it) · win7-x64 17 MB · win7-x86 17 MB ·
Linux arm64 18 MB · x86_64 19 MB. Most of a binary is the embedded bit and machine database (`data/`).

## What was tested how
- 0.1.85 (2026-12-25): release suite, both UI sweeps (desktop and phone size), export audit: all passed. The seven new engine
  tests were run once against the old code: six fail, the bit-without-diameter one hangs (stopped at 7 GB). Packages: Mac on
  both processor kinds (notarized), Windows on the PC (setup, x64, both win7 builds: start, save, a job can't be closed, files
  signed), Linux machine (ARM .deb, x86_64 archive: install, save, job, restore after a kill, remove). The same G-code from
  every one. Self-update from 0.1.84: Mac 10 s (signature valid), Windows 4 s. Not tried: the update on Linux, a full disk
  during an export, a failed restore of a safety copy (both fixes have no test), anything on a real machine.
- 0.1.84 (2026-12-24): suite 576 passed, 0 failed, both UI sweeps, export audit. Account saves: two computers, two browser tabs, offline, the same
  instant 100 times, the 0.1.83 client against the new server, a copy of the live database (4,349 documents unchanged). Browser safety
  copy: Chrome killed 6 times, 6 copies back. Packages as 0.1.83, the same G-code from every one. Self-update: Windows 0.1.83 to 0.1.84 in
  4 s, with the new updater 3 s; Linux tar.gz: 0.1.83's updater gave up (30 s limit), the new one 10 s, settings kept; Linux .deb: the
  file arrives, its folder opens. Mac (in the afternoon): 0.1.83 to 0.1.84 under 5 s on two of three tries (the first gave up and
  opened the download page, cause not found), the new updater 6 s, restarted, signed and notarized, settings kept. Not tried: a real machine, Windows 7 / 8, Phosphor's
  app against the new server.
- 0.1.83 (2026-12-24): full suite, both UI sweeps and the export audit without a failure. Stop: port tests on real pseudo ports on
  the Mac and on Linux (full, slow, silent, gone), a stand-in full port in a Windows program on the Windows 11 PC, the web app in
  headless Chrome with a fake board (15 of 15 Stops, sleep by a shifted clock, red bar in 13 languages). Packages: Mac arm64 + Rosetta,
  notarized; Windows 11: setup, installed copy, x64, win7-x64, win7-x86, all signatures valid; four Linux containers + the Linux
  desktop; same G-code from every package started. Self-update 0.1.82 to 0.1.83: Mac 6 s; Windows gave up twice (30 s limit for the
  whole download), third try worked. Not tried: a real machine, a real full COM port on Windows, a real computer sleep, Windows 7 / 8.
- 0.1.82 (2026-12-24): 556 tests, three UI sweeps (typing, buttons, keyboard) at desktop and phone size, export audit over every style, damaged
  files. Mac (Apple + Intel, notarized, project opened from Finder), Windows 11 (setup, installed program, x64 zip and both win7 zips signed
  Valid; job running = close refused), four Linux packages in containers + the Linux desktop: the same G-code from every package tried.
  0.1.81 updated itself in 4 s (Windows) and 6 s (Mac); seconds after publishing GitHub still named 0.1.81 as the newest. Killing the app on
  Linux showed that the safety copy waited for the next mouse move: fixed after 0.1.82.
- 0.1.81 (2026-12-23): as 0.1.80, first signed Windows files: Valid on the Windows 11 laptop for the setup, the installed program, win7-x64
  and win7-x86 (the x64 zip not checked by itself), which start there; 0.1.80 updated itself to the signed 0.1.81 on Windows and the Mac.
  The first Windows try fell back to the download page while GitHub downloads were stalling here. A project with sheets on G55 and G56
  exported through `grbl-m6-in`: the same G-code from every package tried, each file its own offset.
- 0.1.80 (2026-12-23): as 0.1.79 (Windows 11 laptop, Mac arm64 + Rosetta, Linux desktop, containers; 0.1.79 updating itself on Windows
  and the Mac), plus Chinese / Japanese / Korean on Windows, and `gcarve export` of a 3D job: the same G-code from every package tried.
  apt in debian:bookworm-slim hung on the arm64 package list twice; ubuntu:24.04 worked for that .deb.
- 0.1.79 (2026-12-22): Windows 11 laptop (setup, both win7 zips, save over a project, two quick starts, close refused during a
  simulator job, uninstall, 0.1.78 updating itself), Mac arm64 + Rosetta (and 0.1.78 updating itself), Linux desktop (UTM, Debian 13:
  ARM .deb, x86_64 archive), all four Linux packages in containers. Over ssh keep the session open after `uninstall.exe /S`: its helper dies with it.
- Every release text ends with `<!-- urgent-since: 0.1.79 -->` (or a newer urgent version): older copies then open the update box by themselves.
- macOS: `macos/test.sh` ran the universal app natively (arm64) and under Rosetta (x86_64) on macOS 26; both
  rendered showcase.tlp correctly (screenshot checked). `codesign --verify --deep --strict` passes.
- Linux arm64: `linux/test.sh` in debian:bookworm-slim with Xvfb + Mesa llvmpipe: renders showcase.tlp (checked).
- Linux x86_64: `linux/test.sh x86_64` (same, amd64 container under qemu): renders showcase.tlp (checked).
- Windows under Wine: `windows/wine-test.sh [x64] [win7-x64] [win7-x86]` (Docker image `windows/Dockerfile.wine`:
  Debian 13 amd64, Wine 10, Xvfb, Mesa llvmpipe GL 4.5). Runs in its own Colima profile `gcarve-wine` (30 GB disk,
  Rosetta for x86_64) because unpacking the image on the default profile's shared 20 GB disk filled it and crashed
  that VM. Per build: showcase.tlp screenshot (`out/shot-wine-<v>.png`), `run-tests.cmd` under `wine cmd`
  (`out/wine-test-results-<v>.txt`), `--control` screenshot. Wine 8 (Debian 12) can't start the x64 build: no
  bcryptprimitives.dll (Rust std's ProcessPrng; real Windows 10 has it).
  - x64, win7-x64: start, render showcase.tlp correctly, run-tests.cmd PASSED.
  - win7-x86: cannot run on an Apple-silicon Mac. Classic wine32 runs i386 code under qemu-i386 user emulation,
    which gives Wine no trap number in the signal context (`segv_handler Got unexpected trap -1`): the first page
    fault Wine must handle itself (stack growth etc.) kills the process. New-WoW64 Wine (Arch, wine 11) runs 32-bit
    code in a 64-bit process via a 32-bit code segment, which neither Rosetta nor qemu-x86_64 supports. Needs an
    x86_64 Linux host (same script) or a real Windows.
- Real Windows 11 laptop: win7-x64 and win7-x86 (0.1.59), the installer (0.1.60), the update in place (0.1.61) and the
  software renderer (0.1.63) all worked; 0.1.78 again: installer, win7-x64, win7-x86, GCarve Control.

## Unverified
- Windows 7, 8 and 10, and any 32-bit Windows (Wine reports Windows 10 and proves nothing about Windows 7's DLLs).
- macOS older than 26 (10.13–15): only the load commands say 10.13/11.0; nobody ran it there.
- Linux on a real PC (Wayland, GPU drivers, file dialog portal). The .deb was installed and used on a Debian 13 ARM
  desktop in a virtual machine (0.1.78, X11).
