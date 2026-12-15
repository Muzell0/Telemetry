# Telemetry

A PC health app for Windows: clean hidden junk, check drive health, and see every spec in one place. Built with [Tauri](https://tauri.app) (Rust + HTML/CSS/JS), so the exe is small and fast.

![icon](src-tauri/icons/128x128.png)

## What v0.1 does
- **Overview:** space left on every drive, a quick spec summary, drive health at a glance.
- **Clean:** finds the junk Windows never shows you and clears it after a preview:
  GPU shader caches (NVIDIA, AMD, Intel, DirectX, Steam), leftover driver installers, coding caches (pip, uv, npm, Yarn, NuGet, Go), app updater leftovers, browser caches, launcher caches (Discord, Steam, Epic, Battle.net, GOG, Overwolf, Medal), old Roblox versions, temp files, crash dumps, used Windows Update files, Delivery Optimization.
  Optional: empty the Recycle Bin, turn off hibernation, run Windows' DISM component cleanup, close open apps first.
- **Drives:** health and life left, temperature, power-on time, read and write errors, firmware, plus a TRIM button for SSDs. Works for any brand (no Samsung Magician needed).
- **Specs:** CPU, GPU (real VRAM), RAM sticks and slots (with an XMP/EXPO hint), motherboard and BIOS, Windows. One click copies a clean spec summary.

It never touches games, programs, documents, downloads, photos, saves, or browser history and passwords.

## What v0.2 adds
- **Space map:** pick a drive and see what fills it, WizTree style. A box map of folders you can click into, the biggest items in each folder, the biggest files anywhere inside it, and an **Open in Explorer** button for each one. Scanning only reads sizes; nothing is changed.
- **Uninstall:** every installed program (from Windows' own installed programs list) with publisher, install date and real size on disk, plus search and sort. **Uninstall** runs the program's own uninstaller after you confirm. Then Telemetry can check its install folder for leftovers, shows every path inside, and deletes that folder only if you say so. It never edits the registry and never removes shared or system folders.

## Getting the exe
Every push to `main` builds `Telemetry.exe` on GitHub Actions and puts it on the **Latest build** release (Releases on the repo page). Pushing a tag like `v0.1.0` makes a versioned release too.

The exe asks for admin when it opens, because cleaning system caches and reading drive health need it. It isn't code-signed yet, so Windows SmartScreen shows "Windows protected your PC" the first time: click **More info > Run anyway**.

## Developing
- Needs Rust (stable), Node 18+, and the WebView2 runtime (built into Windows 10/11).
- `npm install`, then `npm run dev` to run, `npm run build` for a release exe.
- The UI also opens in a normal browser (`src/index.html`) with demo data, which is handy for styling.

## Layout
- `src/` the UI (plain HTML/CSS/JS, no build step)
- `src-tauri/src/clean.rs` junk scan and cleaning
- `src-tauri/src/sys.rs` drive space, drive health, specs, TRIM
- `src-tauri/src/space.rs` Space map scan (walkdir) and folder/biggest-file queries
- `src-tauri/src/uninstall.rs` installed programs list, running uninstallers, leftover sweep
- `src-tauri/src/util.rs` PowerShell runner, safe delete, folder sizes
- `.github/workflows/build.yml` Windows build

## Roadmap
- v0.2 Space map (WizTree-style scan and treemap) and Uninstaller (BCU-style with leftover sweep). Done.
- Later: read the NTFS Master File Table directly for a much faster Space map scan
- v0.3 Startup apps and processes, app updates via winget, speed test, drive benchmark
- v0.4 Sensors and a health score, NVIDIA shader cache cap, privacy toggles
