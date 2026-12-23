# GCarve

**Free CNC design and toolpath software for Mac, Windows and Linux.** A VCarve alternative: draw or import, make toolpaths, watch the cut in 3D, export safe G-code.

[![Latest release](https://img.shields.io/github/v/release/gworkshopapps/gcarve?label=download&color=1a73e8)](https://github.com/gworkshopapps/gcarve/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/gworkshopapps/gcarve/total?color=1a73e8)](https://github.com/gworkshopapps/gcarve/releases)
[![Web app](https://img.shields.io/badge/try%20it-gcarve.app-f39c12)](https://gcarve.app/app/)

[**Download**](https://github.com/gworkshopapps/gcarve/releases/latest) · [Use it online](https://gcarve.app/app/) · [Website](https://gcarve.app) · [Guides](https://gcarve.app/#guides) · [What's new](https://gcarve.app/changelog/) · [Support](https://gcarve.app/support/)

![GCarve](docs/screenshot.png)

## What it does

- **Toolpaths:** profile (tabs, lead-ins, onion skin, separate finishing pass), pocket (rings, rows, adaptive, two bits), V-carve with one or more clearance bits, inlay, drill, bore and thread milling, chamfer, prism, flute and mouldings, texture, photo V-carve, 3D roughing / finishing / rest machining, rotary turning, drag knife and plasma.
- **Opens:** VCarve projects (.crv), Carbide Create (.c2d), DXF, AutoCAD DWG, SVG, PDF, Illustrator (.ai), EPS, HPGL, LightBurn (.lbrn2), 3D models (STL, 3MF, OBJ, STEP), pictures to trace, and existing G-code (.tap .nc .gcode .ngc .cnc): the bit is recognised, the program simulated, checked and re-posted.
- **Check before you cut:** 3D simulation, a safety check on every export (rapids in material, cuts into the spoilboard, spindle off at the end and before every tool change), keep-out areas for clamps, an air-cut test file.
- **Machines and bits:** 110+ post-processors (WinCNC, GRBL, Mach3/4, LinuxCNC, ShopBot, Masso, Centroid, UCCNC and more, plus your Vectric .pp files), 29,000+ bits with maker chip loads and 2,100+ machines.
- **Shop extras:** wizards for signs, boxes, cabinets, doors, trays, clocks and cut plans, nesting, tiling for boards longer than the table, two-sided jobs, variables and constraints, job time with your machine's acceleration, setup sheets, 3Dconnexion SpaceMouse.
- **GCarve Control:** runs the job on GRBL, grblHAL and FluidNC machines over USB or the network.
- **Scripts and AI assistants:** a command line (below) and a built-in MCP server, off until you turn it on.
- **13 languages.**

## Download

Get the file for your computer from the [latest release](../../releases/latest).

| Your computer | File |
|---|---|
| macOS (Apple silicon and Intel) | `GCarve-<version>-macOS.dmg` |
| Windows 7 to 11, installer | `GCarve-<version>-Windows-setup.exe` |
| Windows 10 / 11 (64-bit), no install | `GCarve-<version>-Windows-x64.zip` |
| Windows 7 / 8 (64-bit), no install | `GCarve-<version>-Windows-win7-x64.zip` |
| Windows 7 / 8 (32-bit), no install | `GCarve-<version>-Windows-win7-x86.zip` |
| Linux x86_64 | `GCarve-<version>-Linux-x86_64.tar.gz` |
| Linux ARM64 (Raspberry Pi 4 / 5, ARM laptops) | `GCarve-<version>-Linux-aarch64.tar.gz` |
| Debian / Ubuntu x86_64, package | `GCarve-<version>-Linux-x86_64.deb` |
| Debian / Ubuntu ARM64, package | `GCarve-<version>-Linux-aarch64.deb` |

With Homebrew on a Mac: `brew tap gworkshopapps/tap && brew trust gworkshopapps/tap && brew install --cask gcarve`.

`SHA256SUMS.txt` in the release lists a checksum for every file: `shasum -a 256 -c SHA256SUMS.txt`.

### First start

- **macOS:** open the .dmg, drag GCarve to Applications and double-click it. The app is signed and notarized by Apple.
- **Windows:** run the setup file (no administrator rights needed), or unzip and run `gcarve.exe`. Since 0.1.81 the setup and the programs are signed (Fill in the Blank, LLC). Windows may still ask for a while: **More info → Run anyway**. Settings live in `%APPDATA%\GCarve`. On Windows 10 / 11 without a working graphics driver it starts on the software renderer it brings along.
- **Linux:** on Debian / Ubuntu, `sudo apt install ./GCarve-<version>-Linux-<arch>.deb` (removes with `sudo apt remove gcarve`). Otherwise `tar xzf` the file, then run `./gcarve` (or `./install.sh` to add it to your applications menu). Needs OpenGL 2.0 (Mesa is fine).

Your bit library, machines and settings stay on your computer. Signing in with a free account (optional on the desktop) adds cloud projects and shared libraries. GCarve tells you when a newer version is out and can install it.

## System requirements

- **macOS:** Apple silicon or Intel.
- **Windows:** 10 or 11 (64-bit), or 7 / 8 (64-bit and 32-bit builds). No administrator rights.
- **Linux:** x86-64 or ARM64 (Raspberry Pi 4 / 5), glibc 2.31 or newer (Debian 11, Ubuntu 20.04 and later).
- **All:** OpenGL 2.0 graphics (any driver of the last ~15 years; Mesa is fine).

## Command line

The desktop program also works without its window (on a Mac it is `/Applications/GCarve.app/Contents/MacOS/gcarve`):

```sh
gcarve info drawing.svg                 # what is in a file
gcarve check job.tlp                    # every toolpath: time, warnings, safety findings
gcarve export job.tlp --out folder      # G-code (--post <id>, --air-cut, --anyway)
gcarve convert file.crv file.svg        # to .svg, .dxf, .dwg or .tlp
gcarve posts                            # the G-code styles for --post
gcarve fonts                            # fonts the Text tool offers
gcarve mcp                              # connects an AI assistant to the open window
```

`--json` prints data, `gcarve --help` the full list. Exit codes: 0 done, 1 failed, 2 wrong command line, 3 refused by the safety check.

## Not what you need?

The browser version at [gcarve.app/app](https://gcarve.app/app/) is the same program, with nothing to install. It needs a free account (3 cloud projects included; Pro adds 200 projects and team sharing). The desktop apps here are free.

## FAQ

**Is it really free?** Yes, the desktop apps are free, G-code export included. The online version needs a free account (3 cloud projects); Pro ($7/month) adds 200 cloud projects and team sharing.

**Does it work offline?** Yes. Bits, machines and settings stay on your computer.

**Can I open my VCarve files?** Yes. `.crv` projects open directly, without VCarve: vectors on their layers, every sheet, text as outlines, bits, and profile, pocket, drill, V-carve and chamfer toolpaths. Check the toolpaths before you cut. The .crv file is never changed.

**Can I use my Vectric post-processor?** Yes: **Toolpaths › Machine, Board and Bits › Post-Processors… › Upload posts…**.

## Help and feedback

- Questions, bugs and requests: [gcarve.app/support](https://gcarve.app/support/) or **Help › Report a Bug** and **Request a Change** inside the app.
- Please attach the file that went wrong; the **Export → Setup sheet** and the in-app safety list help us see what happened.

## Safety

GCarve checks every toolpath (rapids in material, cuts below the board, spindle off at the end of every file), but **you are responsible for checking your G-code and your machine before cutting.** Run an air cut first (Toolpaths › Export Air-Cut Test).

## Licence

GCarve is free to use. The program and its files are © Fill in the Blank, all rights reserved; see the [Terms](https://gcarve.app/terms/) and [Privacy](https://gcarve.app/privacy/) pages, and [LICENSE](LICENSE) for the source.

## Build from source

The desktop app's source is in `rust/` (engine `gcarve-core`, shared UI `gcarve-ui`, the app `gcarve-app`); the bit and machine database it embeds is in `data/`. You need [Rust](https://rustup.rs) (stable).

```sh
cd rust
cargo run -p gcarve-app --release      # run it
cargo test --workspace                 # tests
```

Packaging scripts for macOS, Windows and Linux are in `rust/packaging/`. The source is published to read and to build for your own use; see [LICENSE](LICENSE). The website and account server are not part of this repository.
